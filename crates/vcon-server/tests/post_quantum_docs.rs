// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The post-quantum key-exchange claims of the home page, the README and the
//! page `website/content/docs/post-quantum-tls.md` are held to the code:
//!
//! - the home page's section "Post-quantum key exchange first" stands word
//!   for word in the README, with the site's links written as vcon-server.com
//!   addresses, and names the hybrid group and the docs page;
//! - each row of the page's table "What each connection uses" names a file
//!   that exists and the way that file gets its key exchange. A row that says
//!   `tls::provider()` names a file whose code outside its test module calls
//!   `tls::provider()`, `tls::install_default(` (with a TLS profile) or a
//!   profile's `.server_config(` or `.client_builder(`; a row that says the AWS
//!   SDK names the manifest that turns on the SDK's AWS-LC client; a row that
//!   says aws-config's default HTTPS client names the manifest whose
//!   aws-config line turns that client on, and names SSO only when that line
//!   also turns on aws-config's `sso` feature;
//! - every source file outside `src/tls` whose code outside its test module
//!   makes one of those calls is named by a `tls::provider()` row, so a new
//!   connection cannot be left off the page, and a row cannot claim the
//!   provider for a file that does not use it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The repository root, two levels above this crate.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    let path = root().join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The home page's section that the README repeats.
const HOME_HEADING: &str = "Post-quantum key exchange first";
/// The page that lists each connection.
const PAGE: &str = "website/content/docs/post-quantum-tls.md";
/// The section of that page that holds the table.
const TABLE_HEADING: &str = "What each connection uses";
/// The calls that give a connection the provider of its TLS profile, which
/// is the hybrid-first `tls::provider()` under the default profile.
const PROVIDER_CALLS: [&str; 5] = [
    "tls::provider()",
    "tls::install_default(",
    ".server_config(",
    ".client_builder()",
    "https_client_builder(",
];
/// What a row's last cell says for a connection built on the provider.
const PROVIDER_MARK: &str = "`tls::provider()`";
/// What a row's last cell says for the S3 client, and what its manifest
/// must hold for that to be true.
const SDK_MARK: &str = "AWS SDK";
const SDK_FEATURE: &str = "features = [\"rustls-aws-lc\"]";
/// What a row's last cell says for the AWS credential chain's own HTTPS
/// client, and what the manifest's `aws-config` line must hold for that to
/// be true: aws-config's default HTTPS client is AWS-LC through rustls.
const CREDENTIALS_MARK: &str = "aws-config's default HTTPS client";
const CREDENTIALS_FEATURE: &str = "\"default-https-client\"";

/// The aws-config feature that builds its SSO credential provider. Without
/// it a profile that uses SSO fails, so the credentials row cannot name SSO.
const SSO_FEATURE: &str = "\"sso\"";

/// The text under the `## {heading}` line, up to the next `## ` heading.
fn section<'a>(text: &'a str, heading: &str) -> &'a str {
    let start_line = format!("## {heading}\n");
    let Some(at) = text.find(&start_line) else {
        return "";
    };
    let body = &text[at + start_line.len()..];
    match body.find("\n## ") {
        Some(end) => &body[..end],
        None => body,
    }
}

/// `text` with every run of whitespace made one space, trimmed.
fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` with each site link `(@/docs/<name>.md)` or
/// `(@/docs/<name>.md#<anchor>)` written as the README writes it,
/// `(https://vcon-server.com/docs/<name>/)` with the anchor after the slash.
fn site_links_as_urls(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("(@/docs/") {
        out.push_str(&rest[..at]);
        let after = &rest[at + "(@/docs/".len()..];
        let Some(end) = after.find(')') else {
            out.push_str(&rest[at..]);
            return out;
        };
        let target = &after[..end];
        let (page, anchor) = target.split_once('#').unwrap_or((target, ""));
        let name = page.strip_suffix(".md").unwrap_or(page);
        out.push_str("(https://vcon-server.com/docs/");
        out.push_str(name);
        out.push('/');
        if !anchor.is_empty() {
            out.push('#');
            out.push_str(anchor);
        }
        out.push(')');
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// What is wrong with the home page's post-quantum section and its copy in
/// the README.
fn home_findings(home: &str, readme: &str) -> Vec<String> {
    let body = section(home, HOME_HEADING).trim();
    if body.is_empty() {
        return vec![format!(
            "the home page has no section \"## {HOME_HEADING}\""
        )];
    }
    let mut found = Vec::new();
    if !body.contains("X25519MLKEM768") {
        found.push("the home page's section does not name X25519MLKEM768".to_owned());
    }
    if !body.contains("(@/docs/post-quantum-tls.md") {
        found.push("the home page's section does not link the post-quantum TLS page".to_owned());
    }
    if !body.contains("By default") {
        found.push(
            "the home page's section does not scope the hybrid to the default (\"By default\")"
                .to_owned(),
        );
    }
    if !body.contains("ML-KEM-1024") {
        found.push(
            "the home page's section does not name the cnsa2 profile's ML-KEM-1024".to_owned(),
        );
    }
    if !body.contains("(@/docs/cnsa2-tls.md") {
        found.push("the home page's section does not link the CNSA 2.0 page".to_owned());
    }
    if !squeeze(readme).contains(&squeeze(&site_links_as_urls(body))) {
        found.push("README.md does not carry the home page's section word for word".to_owned());
    }
    found
}

/// The home page's front-matter value `pq_line`: the hero's post-quantum
/// line, one TOML basic string on one line.
fn pq_line(home: &str) -> Option<&str> {
    let front = home.strip_prefix("+++\n")?.split("\n+++").next()?;
    front
        .lines()
        .find_map(|line| line.strip_prefix("pq_line = \"")?.strip_suffix('"'))
}

/// What is wrong with the hero's post-quantum line (`[extra] pq_line`), the
/// template that shows it, and its copy in the README. It names the hybrid
/// group and says it is on by default, names the CNSA 2.0 profile and its
/// ML-KEM-1024, links the post-quantum TLS page, does not say "offered
/// first" (true of the connections the server makes, not of its listeners,
/// which follow the client's order), is rendered in the first section
/// before the buttons, and stands in the README with its links as
/// vcon-server.com addresses.
fn headline_findings(home: &str, template: &str, readme: &str) -> Vec<String> {
    let Some(line) = pq_line(home).map(str::trim).filter(|l| !l.is_empty()) else {
        return vec!["the home page has no pq_line".to_owned()];
    };
    let mut found = Vec::new();
    if !line.contains("X25519MLKEM768") {
        found.push("pq_line does not name X25519MLKEM768".to_owned());
    }
    if !line.contains("on by default") {
        found.push("pq_line does not say the hybrid is \"on by default\"".to_owned());
    }
    if !line.contains("CNSA 2.0") {
        found.push("pq_line does not name the CNSA 2.0 profile".to_owned());
    }
    if !line.contains("ML-KEM-1024") {
        found.push("pq_line does not name the CNSA 2.0 profile's ML-KEM-1024".to_owned());
    }
    if !line.contains("(@/docs/post-quantum-tls.md") {
        found.push("pq_line does not link the post-quantum TLS page".to_owned());
    }
    if line.contains("offered first") {
        found.push("pq_line says \"offered first\", which the listeners do not do".to_owned());
    }
    let hero = template.split("</section>").next().unwrap_or("");
    let shown = hero.find("{{ x.pq_line | markdown(inline=true) | safe }}");
    let cta = hero.find("class=\"cta\"");
    if shown.is_none() || cta.is_some_and(|cta| Some(cta) < shown) {
        found.push("the home page's hero does not render x.pq_line before its buttons".to_owned());
    }
    if !squeeze(readme).contains(&squeeze(&site_links_as_urls(line))) {
        found.push("README.md does not carry pq_line word for word".to_owned());
    }
    found
}

/// One row of the table: the connection, the file it is built in, and how
/// it gets its key exchange.
#[derive(Debug)]
struct Row {
    connection: String,
    file: String,
    key_exchange: String,
}

/// The cells of a Markdown table row, trimmed.
fn cells(line: &str) -> Vec<String> {
    line.trim()
        .trim_start_matches('|')
        .trim_end_matches('|')
        .split('|')
        .map(|c| c.trim().to_owned())
        .collect()
}

/// The rows of the first table in `text`, without its header and its
/// separator line. A row's file is the first code span of its third cell.
fn rows(text: &str) -> Result<Vec<Row>, String> {
    let lines: Vec<&str> = text
        .lines()
        .skip_while(|l| !l.trim_start().starts_with('|'))
        .take_while(|l| l.trim_start().starts_with('|'))
        .collect();
    let mut out = Vec::new();
    for line in lines.iter().skip(2) {
        let c = cells(line);
        let [connection, _side, built_in, key_exchange] = c.as_slice() else {
            return Err(format!("a row without four cells: {line}"));
        };
        let file = built_in
            .split('`')
            .nth(1)
            .ok_or_else(|| format!("a row that names no file in code: {line}"))?;
        out.push(Row {
            connection: connection.clone(),
            file: file.to_owned(),
            key_exchange: key_exchange.clone(),
        });
    }
    Ok(out)
}

/// A Rust source file without its inline test modules: each
/// `#[cfg(test)]` at the start of a line followed by a `mod <name> {` line,
/// through the `}` that rustfmt puts at the start of a line to close it.
/// An item marked `#[cfg(test)]` inside other code is kept.
fn outside_tests(source: &str) -> String {
    let mut kept = String::new();
    let mut lines = source.lines().peekable();
    while let Some(line) = lines.next() {
        let opens_module = |next: &str| {
            let next = next
                .strip_prefix("pub(crate) ")
                .or_else(|| next.strip_prefix("pub "))
                .unwrap_or(next);
            next.starts_with("mod ") && next.trim_end().ends_with('{')
        };
        if line == "#[cfg(test)]" && lines.peek().is_some_and(|next| opens_module(next)) {
            for skipped in lines.by_ref() {
                if skipped == "}" {
                    break;
                }
            }
            continue;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    kept
}

fn calls_the_provider(source: &str) -> bool {
    let code = outside_tests(source);
    PROVIDER_CALLS.iter().any(|call| code.contains(call))
}

/// What is wrong with the page's table, given each file the rows name
/// (`file`, None for a file that does not exist) and the source files whose
/// release code calls the provider (`callers`).
fn table_findings(
    page: &str,
    file: &dyn Fn(&str) -> Option<String>,
    callers: &BTreeSet<String>,
) -> Vec<String> {
    let table = section(page, TABLE_HEADING);
    if table.is_empty() {
        return vec![format!("the page has no section \"## {TABLE_HEADING}\"")];
    }
    let rows = match rows(table) {
        Ok(rows) if !rows.is_empty() => rows,
        Ok(_) => return vec!["the table has no rows".to_owned()],
        Err(e) => return vec![e],
    };
    let mut found = Vec::new();
    let mut named = BTreeSet::new();
    for row in &rows {
        let Some(text) = file(&row.file) else {
            found.push(format!("{}: {} does not exist", row.connection, row.file));
            continue;
        };
        if row.key_exchange.contains(PROVIDER_MARK) {
            named.insert(row.file.clone());
            if !calls_the_provider(&text) {
                found.push(format!(
                    "{}: {} calls neither tls::provider() nor tls::install_default() outside its tests",
                    row.connection, row.file
                ));
            }
        } else if row.key_exchange.contains(CREDENTIALS_MARK) {
            let aws_config = text
                .lines()
                .find(|line| line.trim_start().starts_with("aws-config "));
            if !aws_config.is_some_and(|line| line.contains(CREDENTIALS_FEATURE)) {
                found.push(format!(
                    "{}: {} has no aws-config line with {CREDENTIALS_FEATURE}",
                    row.connection, row.file
                ));
            }
            if row.connection.contains("SSO")
                && !aws_config.is_some_and(|line| line.contains(SSO_FEATURE))
            {
                found.push(format!(
                    "{}: {} has no aws-config line with {SSO_FEATURE}, so the row cannot name SSO",
                    row.connection, row.file
                ));
            }
        } else if row.key_exchange.contains(SDK_MARK) {
            if !text.contains(SDK_FEATURE) {
                found.push(format!(
                    "{}: {} does not turn on the SDK's AWS-LC client ({SDK_FEATURE})",
                    row.connection, row.file
                ));
            }
        } else {
            found.push(format!(
                "{}: the row says neither {PROVIDER_MARK} nor {SDK_MARK}",
                row.connection
            ));
        }
    }
    for caller in callers.difference(&named) {
        found.push(format!("{caller} calls the provider and no row names it"));
    }
    found
}

/// Every `.rs` file under `dir`.
fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
            .path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// The source files, as paths from the repository root, whose release code
/// calls the provider: every `crates/*/src` file but the `tls` module that
/// defines it and files that are tests as a whole.
fn provider_callers() -> BTreeSet<String> {
    let root = root();
    let mut files = Vec::new();
    for krate in std::fs::read_dir(root.join("crates")).expect("read crates/") {
        let src = krate.expect("a crate").path().join("src");
        if src.is_dir() {
            rust_files(&src, &mut files);
        }
    }
    files
        .iter()
        .filter_map(|path| {
            let rel = path
                .strip_prefix(&root)
                .expect("under the root")
                .to_string_lossy()
                .replace('\\', "/");
            let name = path.file_name()?.to_string_lossy().into_owned();
            let defines = rel == "crates/vcon-server/src/tls.rs"
                || rel.starts_with("crates/vcon-server/src/tls/");
            let a_test = name == "tests.rs" || name.ends_with("_tests.rs");
            if defines || a_test {
                return None;
            }
            let source = std::fs::read_to_string(path).ok()?;
            calls_the_provider(&source).then_some(rel)
        })
        .collect()
}

#[test]
fn the_readme_carries_the_home_pages_post_quantum_section() {
    let found = home_findings(&read("website/content/_index.md"), &read("README.md"));
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn the_page_names_every_connection_and_how_it_gets_its_key_exchange() {
    let callers = provider_callers();
    assert!(
        callers.contains("crates/vcon-server/src/api.rs"),
        "the walk found the listener's file: {callers:?}"
    );
    let file = |path: &str| std::fs::read_to_string(root().join(path)).ok();
    let found = table_findings(&read(PAGE), &file, &callers);
    assert!(found.is_empty(), "{found:#?}");
}

// ---- The checks themselves, on made-up pages ----

const HOME: &str = "+++\n+++\n\n## Post-quantum key exchange first\n\nBy default X25519MLKEM768 first; cnsa2 ML-KEM-1024 [c](@/docs/cnsa2-tls.md).\n[Post-quantum TLS](@/docs/post-quantum-tls.md#steps) says how.\n\n## Next\n";

#[test]
fn a_readme_with_the_section_and_its_links_as_urls_passes() {
    let readme = "# x\n\nBy default X25519MLKEM768 first; cnsa2\nML-KEM-1024 [c](https://vcon-server.com/docs/cnsa2-tls/). [Post-quantum TLS](https://vcon-server.com/docs/post-quantum-tls/#steps)\nsays how.\n";
    assert_eq!(
        home_findings(HOME, readme),
        Vec::<String>::new(),
        "the same words, wrapped differently, with the link as a URL"
    );
}

#[test]
fn a_readme_without_the_section_is_named() {
    assert_eq!(
        home_findings(HOME, "# x\n\nBy default X25519MLKEM768 first.\n"),
        ["README.md does not carry the home page's section word for word"],
        "the README lacks the link sentence"
    );
}

#[test]
fn a_home_page_without_the_section_is_named() {
    assert_eq!(
        home_findings("+++\n+++\n\n## Other\n", "x"),
        ["the home page has no section \"## Post-quantum key exchange first\""],
        "no section at all"
    );
}

#[test]
fn a_section_without_the_group_or_the_page_link_is_named() {
    let home =
        "## Post-quantum key exchange first\n\nBy default, ML-KEM-1024 [c](@/docs/cnsa2-tls.md).\n";
    assert_eq!(
        home_findings(
            home,
            "By default, ML-KEM-1024 [c](https://vcon-server.com/docs/cnsa2-tls/)."
        ),
        [
            "the home page's section does not name X25519MLKEM768",
            "the home page's section does not link the post-quantum TLS page",
        ],
        "both parts missing"
    );
}

#[test]
fn a_section_that_does_not_scope_the_hybrid_to_the_default_is_named() {
    let home = "## Post-quantum key exchange first\n\nX25519MLKEM768 first. [p](@/docs/post-quantum-tls.md)\n";
    let readme = "X25519MLKEM768 first. [p](https://vcon-server.com/docs/post-quantum-tls/)";
    assert_eq!(
        home_findings(home, readme),
        [
            "the home page's section does not scope the hybrid to the default (\"By default\")",
            "the home page's section does not name the cnsa2 profile's ML-KEM-1024",
            "the home page's section does not link the CNSA 2.0 page",
        ],
        "an unconditional claim, silent on cnsa2"
    );
}

// ---- The hero's post-quantum line ----

const LINE: &str = "Hybrid X25519MLKEM768 on by default; [CNSA 2.0](@/docs/cnsa2-tls.md) uses ML-KEM-1024. [Post-quantum TLS](@/docs/post-quantum-tls.md)";
const LINE_README: &str = "Hybrid X25519MLKEM768 on by default; [CNSA 2.0](https://vcon-server.com/docs/cnsa2-tls/) uses ML-KEM-1024.\n[Post-quantum TLS](https://vcon-server.com/docs/post-quantum-tls/)";
const HERO: &str = "<section class=\"hero\">\n  <h1>{{ x.headline }}</h1>\n  <p class=\"lead\">{{ section.description }}</p>\n  <p class=\"notice\">{{ x.notice | markdown(inline=true) | safe }}</p>\n  <p class=\"notice\">{{ x.pq_line | markdown(inline=true) | safe }}</p>\n  <p class=\"cta\">\n  </p>\n</section>\n<section>\n";

fn home_with_line(line: &str) -> String {
    format!("+++\ntitle = \"t\"\n[extra]\npq_line = \"{line}\"\n+++\n\nBody.\n")
}

#[test]
fn the_hero_shows_the_post_quantum_line_and_the_readme_carries_it() {
    let found = headline_findings(
        &read("website/content/_index.md"),
        &read("website/templates/index.html"),
        &read("README.md"),
    );
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_line_in_the_hero_and_the_readme_passes() {
    assert_eq!(
        headline_findings(
            &home_with_line(LINE),
            HERO,
            &format!("# x\n\n{LINE_README}\n")
        ),
        Vec::<String>::new(),
        "the line, rendered in the hero, carried with URLs"
    );
}

#[test]
fn a_home_page_without_the_line_is_named() {
    assert_eq!(
        headline_findings("+++\n[extra]\n+++\n", HERO, "x"),
        ["the home page has no pq_line"],
        "no line"
    );
}

#[test]
fn a_line_missing_its_parts_is_named() {
    let line = "Post-quantum always.";
    assert_eq!(
        headline_findings(&home_with_line(line), HERO, line),
        [
            "pq_line does not name X25519MLKEM768",
            "pq_line does not say the hybrid is \"on by default\"",
            "pq_line does not name the CNSA 2.0 profile",
            "pq_line does not name the CNSA 2.0 profile's ML-KEM-1024",
            "pq_line does not link the post-quantum TLS page",
        ],
        "every part missing"
    );
}

#[test]
fn a_line_that_says_offered_first_is_named() {
    let line = LINE.replace("on by default", "on by default, offered first");
    let readme = LINE_README.replace("on by default", "on by default, offered first");
    assert_eq!(
        headline_findings(&home_with_line(&line), HERO, &readme),
        ["pq_line says \"offered first\", which the listeners do not do"],
        "the listeners follow the client's order"
    );
}

#[test]
fn a_template_that_does_not_render_the_line_in_the_hero_is_named() {
    let below = HERO.replace(
        "  <p class=\"notice\">{{ x.pq_line | markdown(inline=true) | safe }}</p>\n",
        "",
    ) + "<p>{{ x.pq_line | markdown(inline=true) | safe }}</p>\n";
    assert_eq!(
        headline_findings(&home_with_line(LINE), &below, LINE_README),
        ["the home page's hero does not render x.pq_line before its buttons"],
        "rendered below the hero"
    );
}

#[test]
fn a_readme_without_the_line_is_named() {
    assert_eq!(
        headline_findings(&home_with_line(LINE), HERO, "# x\n"),
        ["README.md does not carry pq_line word for word"],
        "missing from the README"
    );
}

#[test]
fn site_links_become_the_readmes_urls() {
    assert_eq!(
        site_links_as_urls("[a](@/docs/x.md) and [b](@/docs/y.md#z) and [c](https://e.example)"),
        "[a](https://vcon-server.com/docs/x/) and [b](https://vcon-server.com/docs/y/#z) and [c](https://e.example)",
        "page links rewritten, other links kept"
    );
}

/// A page with one table of the given rows.
fn page(rows: &[&str]) -> String {
    let mut text = String::from(
        "## What each connection uses\n\n| Connection | Side | Built in | Key exchange |\n|---|---|---|---|\n",
    );
    for row in rows {
        text.push_str(row);
        text.push('\n');
    }
    text.push_str("\n## After\n");
    text
}

const USES: &str = "fn f() { let p = crate::tls::provider(); }\n#[cfg(test)]\nmod tests {\n}\n";
const TEST_ONLY: &str =
    "fn f() {}\n#[cfg(test)]\nmod tests {\n    fn g() { crate::tls::provider(); }\n}\n";

fn files(path: &str) -> Option<String> {
    match path {
        "a.rs" => Some(USES.to_owned()),
        "t.rs" => Some(TEST_ONLY.to_owned()),
        "Cargo.toml" => Some(format!(
            "x = {{ {SDK_FEATURE} }}\naws-config = {{ features = [{CREDENTIALS_FEATURE}] }}\n"
        )),
        "Other.toml" => Some(format!("x = {{ features = [{CREDENTIALS_FEATURE}] }}\n")),
        "Plain.toml" => Some("x = 1\n".to_owned()),
        _ => None,
    }
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn a_table_that_matches_the_code_passes() {
    let text = page(&[
        "| Listener | server | `a.rs` | `tls::provider()`: X25519MLKEM768 first |",
        "| S3 | client | `Cargo.toml` | the AWS SDK's AWS-LC client |",
    ]);
    assert_eq!(
        table_findings(&text, &files, &set(&["a.rs"])),
        Vec::<String>::new(),
        "each row true, every caller named"
    );
}

#[test]
fn a_row_that_claims_the_provider_for_a_file_without_it_is_named() {
    let text = page(&["| Webhook | client | `t.rs` | `tls::provider()` |"]);
    assert_eq!(
        table_findings(&text, &files, &set(&[])),
        [
            "Webhook: t.rs calls neither tls::provider() nor tls::install_default() outside its tests"
        ],
        "a call only in the test module does not count"
    );
}

#[test]
fn a_caller_no_row_names_is_named() {
    let text = page(&["| Listener | server | `a.rs` | `tls::provider()` |"]);
    assert_eq!(
        table_findings(&text, &files, &set(&["a.rs", "b.rs"])),
        ["b.rs calls the provider and no row names it"],
        "b.rs is left off the page"
    );
}

#[test]
fn a_row_naming_a_missing_file_is_named() {
    let text = page(&["| Gone | client | `gone.rs` | `tls::provider()` |"]);
    assert_eq!(
        table_findings(&text, &files, &set(&[])),
        ["Gone: gone.rs does not exist"],
        "the file is not there"
    );
}

#[test]
fn an_sdk_row_needs_the_sdk_feature() {
    let text = page(&["| S3 | client | `Plain.toml` | the AWS SDK's AWS-LC client |"]);
    assert_eq!(
        table_findings(&text, &files, &set(&[])),
        [
            "S3: Plain.toml does not turn on the SDK's AWS-LC client (features = [\"rustls-aws-lc\"])"
        ],
        "the manifest lacks the feature"
    );
}

#[test]
fn a_credentials_row_passes_when_aws_config_has_the_default_client() {
    let text = page(&[
        "| Credentials | client | `Cargo.toml` | aws-config's default HTTPS client: X25519MLKEM768 first |",
    ]);
    assert_eq!(
        table_findings(&text, &files, &set(&[])),
        Vec::<String>::new(),
        "the aws-config line turns the default client on"
    );
}

#[test]
fn a_credentials_row_needs_the_feature_on_the_aws_config_line() {
    for manifest in ["Plain.toml", "Other.toml"] {
        let text = page(&[&format!(
            "| Credentials | client | `{manifest}` | aws-config's default HTTPS client |"
        )]);
        assert_eq!(
            table_findings(&text, &files, &set(&[])),
            [format!(
                "Credentials: {manifest} has no aws-config line with \"default-https-client\""
            )],
            "{manifest}: the feature on another crate's line does not count"
        );
    }
}

#[test]
fn a_credentials_row_naming_sso_needs_the_sso_feature() {
    let text = page(&[
        "| Credentials (STS, SSO) | client | `Cargo.toml` | aws-config's default HTTPS client |",
    ]);
    assert_eq!(
        table_findings(&text, &files, &set(&[])),
        [
            "Credentials (STS, SSO): Cargo.toml has no aws-config line with \"sso\", so the row cannot name SSO"
        ],
        "aws-config without its sso feature has no SSO provider"
    );
}

#[test]
fn a_row_with_neither_mark_is_named() {
    let text = page(&["| Other | client | `a.rs` | classical only |"]);
    assert_eq!(
        table_findings(&text, &files, &set(&[])),
        ["Other: the row says neither `tls::provider()` nor AWS SDK"],
        "a row must say how it gets its key exchange"
    );
}

#[test]
fn a_page_without_the_table_or_with_a_short_row_is_named() {
    assert_eq!(
        table_findings("## Other\n", &files, &set(&[])),
        ["the page has no section \"## What each connection uses\""],
        "no section"
    );
    let text = page(&["| Short | `a.rs` |"]);
    assert_eq!(
        table_findings(&text, &files, &set(&[])),
        ["a row without four cells: | Short | `a.rs` |"],
        "a row with two cells"
    );
}

#[test]
fn only_code_outside_the_test_modules_counts() {
    assert!(calls_the_provider(USES), "a call in release code");
    assert!(!calls_the_provider(TEST_ONLY), "a call only in the tests");
    assert!(
        calls_the_provider("fn f() { tls::install_default(); }"),
        "install_default counts, with no test module at all"
    );
    let item_then_call =
        "fn a() {\n    #[cfg(test)]\n    let x = 1;\n}\nfn b() { crate::tls::provider(); }\n";
    assert!(
        calls_the_provider(item_then_call),
        "an item marked cfg(test) inside a function does not hide the code after it"
    );
    let module_then_call = "#[cfg(test)]\npub(crate) mod tests {\n    fn t() { crate::tls::provider(); }\n}\n\nfn b() { crate::tls::install_default(); }\n";
    assert!(
        calls_the_provider(module_then_call),
        "code after a test module counts"
    );
    let module_only =
        "#[cfg(test)]\npub(crate) mod tests {\n    fn t() { crate::tls::provider(); }\n}\n";
    assert!(
        !calls_the_provider(module_only),
        "a pub(crate) test module is skipped"
    );
}
