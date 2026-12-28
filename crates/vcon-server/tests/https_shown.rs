// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The server speaks HTTPS only, and everything a reader copies from shows
//! it so: no page of the site, README, example client, container file,
//! `--help` text or the OpenAPI document holds an `http://` address, but
//! for the ones [`NAMES`] and [`PASSAGES`] list, each with its reason.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::process::Command;

#[path = "support/cli_help.rs"]
mod cli_help;
#[path = "support/tracked.rs"]
mod tracked;

/// Addresses that are names and not links to follow: XML namespaces, and
/// the ones licence texts hold.
const NAMES: &[&str] = &[
    "http://www.w3.org/",
    "http://s3.amazonaws.com/doc/",
    "http://www.apache.org/licenses/",
    "http://scripts.sil.org/OFL",
];

/// The passages that name plain HTTP on purpose: the file, and what the
/// line holds. None is an address of a vcon-server.
const PASSAGES: &[(&str, &str)] = &[
    // The named option and what it refuses.
    ("configuration.md", "(or `http://` with `allow_http`)"),
    ("configuration.md", "| Accept an `http://` address"),
    ("configuration.md", "| Accept an `http://` endpoint"),
    ("configuration.md", "an `http://` address:"),
    ("configuration.md", "take an `http://` endpoint on any host"),
    ("configuration.md", "`allow_http = true` lets an `http://`"),
    ("openbao-transit.md", "\"http://<...>\" is plain HTTP; ...`"),
    (
        "s3-storage.md",
        "\"http://objects.example.com:9000\" is plain HTTP",
    ),
    (
        "s3-storage.md",
        "\"http://192.0.2.20:9000\" is plain HTTP to another",
    ),
    // Refusals of an address that is not https.
    ("session-origin.md", "`http://`, an upper-case letter"),
    ("tui.md", "| `url` starts with `http://`"),
    (
        "bad-chain.md",
        "`http://` and the path of a file are not taken",
    ),
    (
        "bad-content.md",
        "`http://` and the path of a file are not taken",
    ),
    (
        "vcon-client.md",
        "for a server on this machine: `http://` is always",
    ),
    // The S3 test service a developer runs on the same machine.
    (
        "development.md",
        "VCON_TEST_S3_ENDPOINT=http://127.0.0.1:9000",
    ),
];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Whether a tracked file is one a reader copies from. The changelog tells
/// what was, and the contributors' scripts and tests run stubs.
fn is_shown(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let shown_dir = ["website/", "docs/", "clients/", "assets/"]
        .iter()
        .any(|dir| path.starts_with(dir));
    let console = path.starts_with("crates/vcon-server/console/");
    let unit = [".service", ".container", ".socket", ".timer"]
        .iter()
        .any(|end| name.ends_with(end));
    let container =
        name.contains("Dockerfile") || name.contains("Containerfile") || name.contains("compose.y");
    let page = name.ends_with(".md") && name != "CHANGELOG.md";
    shown_dir || console || unit || container || page || name == "openapi.json"
}

/// Each `http://` of `text` that neither list allows, as `<file>:<line>`
/// with the line; a passage that allowed one is added to `used`.
fn plain<'a>(
    file: &str,
    text: &str,
    used: &mut BTreeSet<(&'a str, &'a str)>,
    passages: &[(&'a str, &'a str)],
) -> Vec<String> {
    let mut found = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let lower = line.to_ascii_lowercase();
        let named = lower
            .match_indices("http://")
            .filter(|(at, _)| {
                !NAMES
                    .iter()
                    .any(|name| lower[*at..].starts_with(&name.to_ascii_lowercase()))
            })
            .count();
        if named == 0 {
            continue;
        }
        let allowed = passages
            .iter()
            .find(|(of, holds)| file.rsplit('/').next() == Some(of) && line.contains(holds));
        match allowed {
            Some(passage) => {
                used.insert(*passage);
            }
            None => found.push(format!("{file}:{}: {}", n + 1, line.trim())),
        }
    }
    found
}

#[test]
fn no_page_example_or_api_description_shows_plain_http() {
    let root = root();
    let files: Vec<String> = tracked::tracked_files(&root)
        .into_iter()
        .filter(|path| is_shown(path))
        .collect();
    for wanted in [
        "README.md",
        "crates/vcon-server/README.md",
        "crates/vcon-server/openapi.json",
        "website/content/docs/getting-started.md",
        "website/content/docs/container.md",
        "clients/curl/vcon-client.sh",
    ] {
        assert!(files.iter().any(|f| f == wanted), "{wanted} is read");
    }
    let mut used = BTreeSet::new();
    let mut found = Vec::new();
    for file in &files {
        let bytes = std::fs::read(root.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        // Fonts and images are not text.
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        found.extend(plain(file, &text, &mut used, PASSAGES));
    }
    assert!(
        found.is_empty(),
        "the server speaks HTTPS only; write https:// here, or list the passage in PASSAGES with \
         its reason:\n{}",
        found.join("\n")
    );
    let stale: Vec<_> = PASSAGES.iter().filter(|p| !used.contains(*p)).collect();
    assert!(
        stale.is_empty(),
        "no line needs these any more; take them out of PASSAGES: {stale:?}"
    );
}

#[test]
fn every_server_the_api_description_names_is_https() {
    let text = std::fs::read_to_string(root().join("crates/vcon-server/openapi.json"))
        .expect("the description");
    let api: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let servers = api["servers"].as_array().expect("servers");
    assert!(!servers.is_empty(), "it names a server");
    for server in servers {
        let url = server["url"].as_str().expect("a url");
        assert!(url.starts_with("https://"), "{url} is https");
    }
}

#[test]
fn no_help_text_shows_plain_http() {
    let mut paths = vec![Vec::new()];
    let mut read = 0;
    let mut cache = HashMap::new();
    while let Some(path) = paths.pop() {
        let help = cli_help::help(&path, &mut cache).unwrap_or_else(|e| panic!("{e}"));
        for sub in help.subcommands.iter().filter(|s| *s != "help") {
            let mut deeper: Vec<String> = path.clone();
            deeper.push(sub.clone());
            paths.push(deeper);
        }
        let out = Command::new(env!("CARGO_BIN_EXE_vcon-server"))
            .args(&path)
            .arg("--help")
            .output()
            .expect("runs");
        let text = String::from_utf8_lossy(&out.stdout);
        let name = format!("vcon-server {} --help", path.join(" "));
        let found = plain(&name, &text, &mut BTreeSet::new(), &[]);
        assert!(found.is_empty(), "{found:?}");
        read += 1;
    }
    assert!(read > 20, "every command's help was read, not {read}");
}

#[test]
fn an_address_is_found_and_only_the_listed_passage_allowed() {
    let passages = [("page.md", "with `allow_http`")];
    let mut used = BTreeSet::new();
    let text = "curl http://vcon.example.com:8443/health\nHTTP://localhost\n\
                xmlns=\"http://www.w3.org/2000/svg\"\n\
                xmlns=\"http://www.w3.org/2000/svg\" and http://a\n\
                an `http://` with `allow_http`\nhttps://vcon.example.com\n";
    let found = plain("docs/page.md", text, &mut used, &passages);
    assert_eq!(
        found,
        [
            "docs/page.md:1: curl http://vcon.example.com:8443/health",
            "docs/page.md:2: HTTP://localhost",
            "docs/page.md:4: xmlns=\"http://www.w3.org/2000/svg\" and http://a",
        ],
        "a name is no address, whatever else the line holds"
    );
    assert_eq!(used.len(), 1, "the passage was used");
    let other = plain(
        "docs/other.md",
        "an `http://` with `allow_http`",
        &mut used,
        &passages,
    );
    assert_eq!(other.len(), 1, "a passage allows its own file alone");
}
