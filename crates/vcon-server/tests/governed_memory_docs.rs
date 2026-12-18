// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The page `website/content/docs/governed-memory.md` says which of the
//! guardrails of "When Voice Becomes Memory" the server meets. Its claims are
//! held to the repository:
//!
//! - each row of its table "What the server does today" links pages that
//!   exist and names, in backticks in the column "Audit actions", only
//!   actions that `contract/audit.json` lists, so a renamed action cannot
//!   leave the page naming one that no record carries;
//! - each topic of its section "What the server does not do yet" is still
//!   absent from the server's code: a change that adds a SCITT or JLINC
//!   integration fails here until the page says so. The consent record
//!   and its enforcement, and the purpose and the signer in the audit
//!   record, are built and are in the table.

use std::path::{Path, PathBuf};

const PAGE: &str = "website/content/docs/governed-memory.md";
const TABLE_HEADING: &str = "What the server does today";
const GAPS_HEADING: &str = "What the server does not do yet";
/// Topics the page lists as not built, with the word that code for each
/// would have to contain.
const ABSENT: [&str; 2] = ["scitt", "jlinc"];
/// The tenant setting that makes a read need consent.
const ENFORCEMENT: &str = "consent_required";
/// What the table says is built about consent: the purpose of a read in
/// the audit record.
const AUDIT_PURPOSE: &str = "purpose and the signer in the audit record";
/// The tenant setting that makes a live vCon expire.
const EXPIRY: &str = "live_retention";
/// The name a mark of human review would carry. The page says nothing marks
/// an insight as reviewed, and no source may name such a mark.
const HUMAN_REVIEW: &str = "human_review";
/// The name of a setting that asks for the capture signal of an audio
/// recording.
const VOICE: &str = "voice_metadata";
/// The convention's member for who spoke. No source may read it: the page
/// says the server does not check the speaker.
const SPEAKER: &str = "voice_speaker";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The lines of the section that starts at heading `title`, up to the next
/// heading of any level.
fn section(text: &str, title: &str) -> Vec<String> {
    let mut lines = text.lines();
    let found = lines
        .by_ref()
        .any(|l| l.starts_with('#') && l.trim_start_matches('#').trim() == title);
    assert!(found, "{PAGE} has no heading {title:?}");
    lines
        .take_while(|l| !l.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// The cells of one row of a Markdown table, without the outer bars.
fn cells(row: &str) -> Vec<&str> {
    row.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect()
}

/// Every `text` between backticks in `cell`.
fn code_spans(cell: &str) -> Vec<&str> {
    cell.split('`').skip(1).step_by(2).collect()
}

fn rows(page: &str) -> Vec<Vec<String>> {
    let body = section(page, TABLE_HEADING);
    let mut table = body.iter().filter(|l| l.trim_start().starts_with('|'));
    let header = cells(
        table
            .next()
            .unwrap_or_else(|| panic!("{TABLE_HEADING:?} holds no table")),
    );
    assert_eq!(
        header,
        ["Guardrail", "Feature", "Audit actions", "Page"],
        "the table's columns"
    );
    table.next(); // the |---| line
    table
        .map(|l| cells(l).into_iter().map(str::to_owned).collect())
        .collect()
}

#[test]
fn every_audit_action_the_table_names_exists() {
    let page = read(&root().join(PAGE));
    let contract: serde_json::Value =
        serde_json::from_str(&read(&root().join("contract/audit.json")))
            .expect("contract/audit.json is JSON");
    let actions: Vec<&str> = contract["actions"]
        .as_array()
        .expect("contract/audit.json: actions")
        .iter()
        .filter_map(|a| a.as_str())
        .collect();
    let rows = rows(&page);
    assert!(
        rows.len() >= 6,
        "the table lists the features the server has: {} rows",
        rows.len()
    );
    for row in &rows {
        assert_eq!(row.len(), 4, "a row has four cells: {row:?}");
        for name in code_spans(&row[2]) {
            assert!(
                actions.contains(&name),
                "row {:?} names the action `{name}`, which contract/audit.json lacks",
                row[0]
            );
        }
    }
}

#[test]
fn every_page_the_table_links_exists() {
    let page = read(&root().join(PAGE));
    let mut linked = 0;
    for row in rows(&page) {
        for target in row[3].split("(@/").skip(1) {
            let path = target
                .split(')')
                .next()
                .and_then(|t| t.split('#').next())
                .expect("split yields a first part");
            assert!(
                root().join("website/content").join(path).is_file(),
                "row {:?} links {path}, which is not a page",
                row[0]
            );
            linked += 1;
        }
    }
    assert!(
        linked >= 6,
        "the table links the pages that describe each feature: {linked} links"
    );
}

#[test]
fn the_gaps_the_page_lists_are_still_gaps() {
    let page = read(&root().join(PAGE));
    let gaps = section(&page, GAPS_HEADING).join("\n").to_lowercase();
    for word in ABSENT {
        assert!(
            gaps.contains(word),
            "{GAPS_HEADING:?} no longer names {word}"
        );
    }
    let mut sources = Vec::new();
    collect(&root().join("crates"), &mut sources);
    for file in sources {
        let text = read(&file).to_lowercase();
        for word in ABSENT {
            assert!(
                !text.contains(word),
                "{} mentions {word}: if the server now does it, move it from {GAPS_HEADING:?} to {TABLE_HEADING:?} in {PAGE}",
                file.display()
            );
        }
    }
}

#[test]
fn insights_are_checked_only_for_their_source_and_only_when_a_tenant_asks() {
    let page = read(&root().join(PAGE));
    let gaps = section(&page, GAPS_HEADING).join("\n").to_lowercase();
    let gaps = gaps.split_whitespace().collect::<Vec<_>>().join(" ");
    for claim in [
        "checks on insights",
        "only when a tenant turns the check on",
        "`analysis_sources` is `off` while unset",
        "`dialog`",
        "`vendor`",
        "does not check what an insight says",
        "human review is still not done",
    ] {
        assert!(
            gaps.contains(claim),
            "{GAPS_HEADING:?} no longer says {claim:?}"
        );
    }
    let rows = rows(&page);
    let row = rows
        .iter()
        .find(|row| row[1].contains("`analysis_sources`"))
        .unwrap_or_else(|| panic!("{TABLE_HEADING:?} has no row for `analysis_sources`"));
    assert_eq!(
        code_spans(&row[2]),
        ["create", "replace"],
        "the audit actions of a refused store"
    );
    let problem = read(&root().join("website/content/problems/analysis-unsourced.md"));
    assert!(
        problem.contains("status = 422"),
        "the problem page says the refusal is a 422"
    );
    let mut sources = Vec::new();
    collect(&root().join("crates"), &mut sources);
    for file in sources {
        assert!(
            !read(&file).contains(HUMAN_REVIEW),
            "{} names {HUMAN_REVIEW}: if a vCon can now be marked as reviewed, change what {GAPS_HEADING:?} says about human review in {PAGE}",
            file.display()
        );
    }
}

#[test]
fn a_recording_is_checked_for_its_codec_and_rate_only_and_only_when_a_tenant_asks() {
    let page = read(&root().join(PAGE));
    let rows = rows(&page);
    let row = rows
        .iter()
        .find(|row| row[1].starts_with(&format!("A tenant's setting `{VOICE}`")))
        .unwrap_or_else(|| panic!("{TABLE_HEADING:?} has no row for `{VOICE}`"));
    assert_eq!(
        code_spans(&row[2]),
        ["create", "replace"],
        "the audit actions of a refused store"
    );
    let claims = row[1].to_lowercase();
    let claims = claims.split_whitespace().collect::<Vec<_>>().join(" ");
    for claim in [
        "`voice_signal`",
        "`codec`",
        "`sampling_rate_hz`",
        "opt-in and per tenant",
        "does not check who spoke",
    ] {
        assert!(
            claims.contains(claim),
            "the row for `{VOICE}` no longer says {claim:?}"
        );
    }
    let gaps = section(&page, GAPS_HEADING).join("\n").to_lowercase();
    let gaps = gaps.split_whitespace().collect::<Vec<_>>().join(" ");
    for claim in [
        "voice and identity",
        "`voice_metadata` is `off` while unset",
        "does not open the audio",
        "never infers a speaker",
        "convention only",
    ] {
        assert!(
            gaps.contains(claim),
            "{GAPS_HEADING:?} no longer says {claim:?}"
        );
    }
    assert!(
        !gaps.contains("records no codec"),
        "{GAPS_HEADING:?} still says the server records no codec"
    );
    let problem = read(&root().join("website/content/problems/voice-unspecified.md"));
    assert!(
        problem.contains("status = 422"),
        "the problem page says the refusal is a 422"
    );
    let mut sources = Vec::new();
    collect(&root().join("crates"), &mut sources);
    for file in sources {
        assert!(
            !read(&file).contains(SPEAKER),
            "{} names {SPEAKER}: if the server now reads a speaker, change what {GAPS_HEADING:?} says about it in {PAGE}",
            file.display()
        );
    }
}

#[test]
fn consent_is_enforced_and_the_page_names_what_is_not_built() {
    let page = read(&root().join(PAGE));
    let table = section(&page, TABLE_HEADING).join("\n");
    assert!(
        table.contains(ENFORCEMENT) && table.contains("Purpose"),
        "{TABLE_HEADING:?} does not name {ENFORCEMENT} and the Purpose header, which enforce consent"
    );
    let gaps = section(&page, GAPS_HEADING).join("\n").to_lowercase();
    assert!(
        !gaps.contains("does not act on it"),
        "{GAPS_HEADING:?} still says the server does not act on a consent record"
    );
    assert!(
        table.to_lowercase().contains(AUDIT_PURPOSE),
        "{TABLE_HEADING:?} no longer names the {AUDIT_PURPOSE:?}"
    );
    let mut sources = Vec::new();
    collect(&root().join("crates"), &mut sources);
    assert!(
        sources.iter().any(|file| read(file).contains(ENFORCEMENT)),
        "no source names {ENFORCEMENT}, and the page says a read needs consent"
    );
}

#[test]
fn a_live_vcon_expires_only_when_a_tenant_asks_and_the_page_says_so() {
    let page = read(&root().join(PAGE));
    let rows = rows(&page);
    let row = rows
        .iter()
        .find(|row| row[1].contains(&format!("`{EXPIRY}`")))
        .unwrap_or_else(|| panic!("{TABLE_HEADING:?} has no row for `{EXPIRY}`"));
    assert_eq!(
        code_spans(&row[2]),
        ["expire", "renew", "purge", "hold"],
        "the audit actions of an expiry, its renewal and what bounds it"
    );
    let claims = row[1].to_lowercase();
    let claims = claims.split_whitespace().collect::<Vec<_>>().join(" ");
    for claim in [
        "opt-in and per tenant",
        "`post /vcons/{uuid}/renew`",
        "expires nothing until one full period has passed",
        "legal hold never expires",
        "in force at the next sweep",
    ] {
        assert!(
            claims.contains(claim),
            "the row for `{EXPIRY}` no longer says {claim:?}"
        );
    }
    let gaps = section(&page, GAPS_HEADING).join("\n").to_lowercase();
    let gaps = gaps.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        !gaps.contains("has no renewal"),
        "{GAPS_HEADING:?} still says a vCon has no renewal"
    );
    for claim in [
        "expiry by default",
        "only for a tenant that sets `live_retention`",
        "off while unset",
    ] {
        assert!(
            gaps.contains(claim),
            "{GAPS_HEADING:?} no longer says {claim:?}"
        );
    }
    let mut sources = Vec::new();
    collect(&root().join("crates"), &mut sources);
    assert!(
        sources.iter().any(|file| read(file).contains(EXPIRY)),
        "no source names {EXPIRY}, and the page says a live vCon can expire"
    );
}

#[test]
fn the_mcp_tool_the_console_and_the_terminal_ui_state_a_purpose_and_the_page_says_so() {
    let page = read(&root().join(PAGE)).to_lowercase();
    for stale in [
        "send no purpose",
        "sends no purpose",
        "takes no purpose",
        "send none",
    ] {
        assert!(
            !page.contains(stale),
            "{PAGE} still says {stale:?}: the MCP tool, the console and the terminal UI state a purpose"
        );
    }
    let gaps = section(&page, &GAPS_HEADING.to_lowercase()).join("\n");
    assert!(
        gaps.contains("purpose") && gaps.contains("vcon_get") && gaps.contains("console"),
        "{GAPS_HEADING:?} does not say how the MCP tool, the console and the terminal UI read under consent"
    );
}

#[test]
fn the_audit_record_states_the_purpose_and_the_signer_and_the_table_says_so() {
    let page = read(&root().join(PAGE));
    let table = section(&page, TABLE_HEADING).join("\n").to_lowercase();
    let gaps = section(&page, GAPS_HEADING).join("\n").to_lowercase();
    assert!(
        table.contains(AUDIT_PURPOSE) && table.contains("signer"),
        "{TABLE_HEADING:?} no longer names the {AUDIT_PURPOSE:?} and the signer"
    );
    assert!(
        !gaps.contains(AUDIT_PURPOSE),
        "{GAPS_HEADING:?} still lists the {AUDIT_PURPOSE:?} as not built"
    );
    let mut sources = Vec::new();
    collect(&root().join("crates/vcon-server/src/audit"), &mut sources);
    sources.push(root().join("crates/vcon-server/src/audit.rs"));
    for word in ["purpose", "signer"] {
        assert!(
            sources
                .iter()
                .any(|f| read(f).to_lowercase().contains(word)),
            "no audit source names a {word}, and the page says a record states one"
        );
    }
}

/// The Rust files of every `src` directory under `dir`.
fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir)
        .expect("read a crates directory")
        .flatten()
    {
        let path = entry.path();
        let name = entry.file_name();
        if path.is_dir() {
            if name != "target" && name != "tests" {
                collect(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs")
            && path.components().any(|c| c.as_os_str() == "src")
        {
            out.push(path);
        }
    }
}
