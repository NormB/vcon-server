// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The home page tells whoever runs the server that recording conversations
//! and keeping them is regulated, and links the page
//! `website/content/docs/recording-law.md`. Both are held here:
//!
//! - the notice (`[extra] recording_notice` of the home page) says each
//!   thing it is there to say, is one line, links the page, is shown by the
//!   home template in a note of its own between the hero and the
//!   introduction, under the heading `recording_title`, and stands word for
//!   word in the README, with its link as a vcon-server.com address;
//! - the page says it is not legal advice and when it was last reviewed,
//!   has the section "Not covered here", links the page of every feature it
//!   relates to a duty, each at a heading that page has, says those features
//!   are tools, not compliance, and gives an https source in every entry of
//!   its sections "By jurisdiction" and "Sector rules", so an entry cannot
//!   be added without one.

mod markdown;

use std::path::{Path, PathBuf};

use markdown::{heading_ids, is_relative, link_targets};

const HOME: &str = "website/content/_index.md";
const TEMPLATE: &str = "website/templates/index.html";
const PAGE: &str = "website/content/docs/recording-law.md";
/// The page, as the notice links it.
const PAGE_LINK: &str = "(@/docs/recording-law.md)";

/// What the notice is there to say, each in the words it uses.
const NOTICE_SAYS: [(&str, &str); 9] = [
    ("is regulated", "that recording and keeping are regulated"),
    (
        "consent of one or all parties",
        "that consent of one or all parties can be required",
    ),
    ("notice to them", "that notice can be required"),
    ("a lawful basis", "that a lawful basis can be required"),
    ("how long the data is kept", "that retention can be limited"),
    ("erased", "that erasure can be a right"),
    ("you are responsible for determining", "who is responsible"),
    (
        "tools, not compliance",
        "that the features are not compliance",
    ),
    ("not legal advice", "that the page is not legal advice"),
];

/// The sections of the page whose `###` entries each need a source.
const SOURCED_SECTIONS: [&str; 2] = ["By jurisdiction", "Sector rules"];

/// The pages of the features the page relates to a duty, as it links them.
const FEATURE_LINKS: [&str; 9] = [
    "@/docs/http-api.md#consent-records",
    "@/docs/http-api.md#reading-under-consent",
    "@/docs/retention-and-holds.md",
    "@/docs/retention-and-holds.md#legal-holds",
    "@/docs/per-party-erasure.md",
    "@/docs/audit-logs.md",
    "@/docs/http-api.md#masked-view",
    "@/docs/tenants-and-keys.md",
    "@/docs/security.md",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    let path = root().join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// `text` with every run of whitespace made one space.
fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The `[extra]` string `key` of a page's TOML front matter.
fn extra(page: &str, key: &str) -> Option<String> {
    let rest = page.strip_prefix("+++\n")?;
    let end = rest.find("\n+++")?;
    let table: toml::Table = rest[..end].parse().ok()?;
    table
        .get("extra")?
        .as_table()?
        .get(key)?
        .as_str()
        .map(str::to_owned)
}

/// What is wrong with the home page's notice on recording law, the
/// template that shows it, and its copy in the README.
fn notice_findings(home: &str, template: &str, readme: &str) -> Vec<String> {
    let title = extra(home, "recording_title").unwrap_or_default();
    let notice = extra(home, "recording_notice").unwrap_or_default();
    if title.trim().is_empty() || notice.trim().is_empty() {
        return vec!["the home page has no recording_title or no recording_notice".to_owned()];
    }
    let mut found = Vec::new();
    for (words, what) in NOTICE_SAYS {
        if !notice.contains(words) {
            found.push(format!("the notice does not say {what} ({words:?})"));
        }
    }
    if !notice.contains(PAGE_LINK) {
        found.push(format!("the notice does not link {PAGE_LINK}"));
    }
    if notice.contains('\n') {
        found.push("the notice is more than one line".to_owned());
    }
    // In a note of its own, after the hero and before the introduction.
    let hero_end = template.find("</section>").unwrap_or(0);
    let intro = template
        .find("<section class=\"intro")
        .unwrap_or(template.len());
    let between = template.get(hero_end..intro).unwrap_or_default();
    let note = between
        .find("<aside")
        .and_then(|at| between[at..].split("</aside>").next());
    match note {
        None => found.push("the home template has no note between hero and intro".to_owned()),
        Some(note) => {
            let tag = note.split('>').next().unwrap_or_default();
            if !tag.contains("role=\"note\"") {
                found.push("the note's element does not have role=\"note\"".to_owned());
            }
            if !tag.contains("aria-labelledby=\"legal-notice-title\"")
                || !note.contains("id=\"legal-notice-title\">{{ x.recording_title }}</h2>")
            {
                found.push("the note is not named by a heading that shows the title".to_owned());
            }
            if !note.contains("{{ x.recording_notice | markdown(inline=true) | safe }}") {
                found.push("the note does not render x.recording_notice".to_owned());
            }
        }
    }
    let copy = format!(
        "**{title}.** {}",
        notice.replace(PAGE_LINK, "(https://vcon-server.com/docs/recording-law/)")
    );
    if !squeeze(readme).contains(&squeeze(&copy)) {
        found.push("README.md does not carry the title and the notice word for word".to_owned());
    }
    found
}

/// The `###` entries of the page's `##` section `heading`: each entry's
/// heading and the text under it.
fn entries(page: &str, heading: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut inside = false;
    for line in page.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            inside = title.trim() == heading;
            continue;
        }
        if !inside {
            continue;
        }
        if let Some(title) = line.strip_prefix("### ") {
            found.push((title.trim().to_owned(), String::new()));
        } else if let Some((_, text)) = found.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    found
}

/// Whether `line` is `Last reviewed: YYYY-MM-DD.`, with or without the dot.
fn is_review_line(line: &str) -> bool {
    let Some(date) = line.trim().strip_prefix("Last reviewed: ") else {
        return false;
    };
    let date = date.trim_end_matches('.').as_bytes();
    date.len() == 10
        && date.iter().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}

/// What is wrong with the page on recording and data-protection law.
fn page_findings(page: &str) -> Vec<String> {
    let mut found = Vec::new();
    if !page.contains("**This page is not legal advice.**") {
        found.push("the page does not open by saying it is not legal advice".to_owned());
    }
    if !page.lines().any(is_review_line) {
        found.push("the page has no line \"Last reviewed: YYYY-MM-DD\"".to_owned());
    }
    if !page.lines().any(|l| l.trim() == "## Not covered here") {
        found.push("the page has no section \"Not covered here\"".to_owned());
    }
    if !squeeze(page).contains("tools, not compliance") {
        found.push("the page does not say the features are tools, not compliance".to_owned());
    }
    let links = link_targets(page);
    for target in FEATURE_LINKS {
        if !links.iter().any(|l| l == target) {
            found.push(format!("the page does not link {target}"));
        }
    }
    for link in &links {
        if link.starts_with("http://") {
            found.push(format!("{link} is not an https address"));
        }
        if is_relative(link) && !link.starts_with("@/") {
            found.push(format!("{link} is a path, which the site does not resolve"));
        }
    }
    for heading in SOURCED_SECTIONS {
        let entries = entries(page, heading);
        if entries.is_empty() {
            found.push(format!("the section {heading:?} has no entry"));
        }
        for (title, text) in entries {
            if !link_targets(&text)
                .iter()
                .any(|l| l.starts_with("https://"))
            {
                found.push(format!("{heading}: {title:?} gives no source"));
            }
        }
    }
    found
}

#[test]
fn the_home_page_carries_the_notice_and_links_the_page() {
    let found = notice_findings(&read(HOME), &read(TEMPLATE), &read("README.md"));
    assert!(found.is_empty(), "the notice on recording law: {found:#?}");
}

/// The feature links of `FEATURE_LINKS` that lead nowhere: a page that is
/// not in the site's content, or a heading that page does not have.
fn broken_feature_links() -> Vec<String> {
    FEATURE_LINKS
        .iter()
        .filter(|target| {
            let path = target.strip_prefix("@/").unwrap_or(target);
            let (file, anchor) = path.split_once('#').unwrap_or((path, ""));
            let file = root().join("website/content").join(file);
            match std::fs::read_to_string(&file) {
                Err(_) => true,
                Ok(text) => !anchor.is_empty() && !heading_ids(&text).contains(anchor),
            }
        })
        .map(|target| (*target).to_owned())
        .collect()
}

#[test]
fn every_feature_the_page_names_has_its_page_and_heading() {
    let broken = broken_feature_links();
    assert!(
        broken.is_empty(),
        "the feature pages {PAGE} must link lead nowhere: {broken:?}"
    );
}

#[test]
fn the_page_says_what_it_is_and_gives_a_source_for_every_entry() {
    let page = read(PAGE);
    let found = page_findings(&page);
    assert!(found.is_empty(), "{PAGE}: {found:#?}");
    let jurisdictions = entries(&page, SOURCED_SECTIONS[0]).len();
    assert!(
        jurisdictions >= 10,
        "the entry reader reached the jurisdictions: {jurisdictions}"
    );
}

// The readers and the rules, on text made here.

const GOOD_NOTICE: &str = "Recording is regulated: the consent of one or all parties, notice to them, a lawful basis, how long the data is kept, erased. you are responsible for determining it. tools, not compliance. [Law](@/docs/recording-law.md), not legal advice.";
const GOOD_TEMPLATE: &str = "<section class=\"hero\">\n</section>\n<aside class=\"x\" role=\"note\" aria-labelledby=\"legal-notice-title\">\n  <h2 id=\"legal-notice-title\">{{ x.recording_title }}</h2>\n  <p>{{ x.recording_notice | markdown(inline=true) | safe }}</p>\n</aside>\n<section class=\"intro home-section\">\n</section>\n";

fn home_with(notice: &str) -> String {
    format!(
        "+++\ntitle = \"t\"\n[extra]\nrecording_title = \"Check\"\nrecording_notice = \"{notice}\"\n+++\n\nBody.\n"
    )
}

fn readme_with(notice: &str) -> String {
    let copy = notice.replace(PAGE_LINK, "(https://vcon-server.com/docs/recording-law/)");
    format!("# x\n\n**Check.** {copy}\n")
}

#[test]
fn a_notice_shown_in_a_note_and_copied_to_the_readme_passes() {
    let found = notice_findings(
        &home_with(GOOD_NOTICE),
        GOOD_TEMPLATE,
        &readme_with(GOOD_NOTICE),
    );
    assert!(found.is_empty(), "the good notice: {found:#?}");
}

#[test]
fn a_home_page_without_the_notice_is_refused() {
    let home = "+++\ntitle = \"t\"\n[extra]\nrecording_title = \"Check\"\n+++\n";
    assert_eq!(
        notice_findings(home, GOOD_TEMPLATE, &readme_with(GOOD_NOTICE)),
        ["the home page has no recording_title or no recording_notice"],
        "a home page whose front matter lacks the notice"
    );
}

#[test]
fn a_notice_that_does_not_link_the_page_or_name_the_operator_is_refused() {
    let notice = GOOD_NOTICE
        .replace(PAGE_LINK, "(@/docs/security.md)")
        .replace("you are responsible for determining", "someone determines");
    let found = notice_findings(&home_with(&notice), GOOD_TEMPLATE, &readme_with(&notice));
    assert_eq!(
        found,
        [
            "the notice does not say who is responsible (\"you are responsible for determining\")",
            "the notice does not link (@/docs/recording-law.md)",
        ],
        "each missing part is named"
    );
}

#[test]
fn a_notice_outside_a_note_or_missing_from_the_readme_is_refused() {
    let in_hero = GOOD_TEMPLATE
        .replace("<aside class=\"x\" role=\"note\"", "<aside class=\"x\"")
        .replace(
            "{{ x.recording_notice | markdown(inline=true) | safe }}",
            "",
        );
    let found = notice_findings(&home_with(GOOD_NOTICE), &in_hero, "# x\n");
    assert_eq!(
        found,
        [
            "the note's element does not have role=\"note\"",
            "the note does not render x.recording_notice",
            "README.md does not carry the title and the notice word for word",
        ],
        "the template's and the README's faults are named"
    );
    let after_intro = "<section class=\"hero\">\n</section>\n<section class=\"intro\">\n</section>\n<aside role=\"note\"></aside>\n";
    assert_eq!(
        notice_findings(
            &home_with(GOOD_NOTICE),
            after_intro,
            &readme_with(GOOD_NOTICE)
        ),
        ["the home template has no note between hero and intro"],
        "a note below the introduction is not the one under the hero"
    );
}

fn good_page() -> String {
    let mut page = String::from(
        "+++\ntitle = \"t\"\n+++\n\n**This page is not legal advice.** Laws change.\nLast reviewed: 2026-12-14.\n\n## By jurisdiction\n\n### One\n\n- [Act](https://law.example/act): a rule.\n\n## Sector rules\n\n### Health\n\n- [Rule](https://law.example/rule)\n\n## Features\n\nThey are tools,\nnot compliance.\n",
    );
    for target in FEATURE_LINKS {
        page.push_str("[a](");
        page.push_str(target);
        page.push_str(")\n");
    }
    page.push_str("\n## Not covered here\n\n- The rest.\n");
    page
}

#[test]
fn the_entry_reader_takes_the_entries_of_one_section() {
    let page = "## A\n\n### One\n\ntext 1\n\n### Two\n\ntext 2\n\n## B\n\n### Three\n\ntext 3\n";
    assert_eq!(
        entries(page, "A"),
        [
            ("One".to_owned(), "\ntext 1\n\n".to_owned()),
            ("Two".to_owned(), "\ntext 2\n\n".to_owned()),
        ],
        "the entries of A, and none of B"
    );
    assert!(entries(page, "C").is_empty(), "no such section, no entry");
}

#[test]
fn the_review_line_reader_takes_a_date_only() {
    assert!(is_review_line("Last reviewed: 2026-12-14."), "a date");
    assert!(is_review_line("  Last reviewed: 2026-12-14"), "no dot");
    assert!(!is_review_line("Last reviewed: December 2026."), "words");
    assert!(!is_review_line("Last reviewed: 2026-12-1."), "a short day");
}

#[test]
fn a_page_with_every_part_passes() {
    let found = page_findings(&good_page());
    assert!(found.is_empty(), "the good page: {found:#?}");
}

#[test]
fn an_entry_without_a_source_is_refused() {
    let page = good_page().replace(
        "### Health\n\n- [Rule](https://law.example/rule)\n",
        "### Health\n\n- A rule, with no link.\n\n### Cards\n\n- [Old](http://law.example/old)\n- [Here](../law.md)\n",
    );
    assert_eq!(
        page_findings(&page),
        [
            "http://law.example/old is not an https address",
            "../law.md is a path, which the site does not resolve",
            "Sector rules: \"Health\" gives no source",
            "Sector rules: \"Cards\" gives no source",
        ],
        "an entry with no link, and one whose only link is not https"
    );
}

#[test]
fn a_page_that_lacks_a_part_is_refused() {
    let page = good_page()
        .replace(
            "**This page is not legal advice.**",
            "This page is a guide.",
        )
        .replace("Last reviewed: 2026-12-14.\n", "")
        .replace("## Not covered here", "## The rest")
        .replace("They are tools,\nnot compliance.", "They help.")
        .replace("[a](@/docs/security.md)\n", "");
    assert_eq!(
        page_findings(&page),
        [
            "the page does not open by saying it is not legal advice",
            "the page has no line \"Last reviewed: YYYY-MM-DD\"",
            "the page has no section \"Not covered here\"",
            "the page does not say the features are tools, not compliance",
            "the page does not link @/docs/security.md",
        ],
        "each missing part is named"
    );
}
