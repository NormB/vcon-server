// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The site and the README tell whoever runs the server that recording
//! conversations and keeping them is regulated, where a reader cannot miss
//! it, and link the page `website/content/docs/recording-law.md`. All of it
//! is held here:
//!
//! - the notice (`[extra] recording_notice` of the home page) says each
//!   thing it is there to say, is one line and short, links the page, and is
//!   shown by the home template in a note of its own before the hero, the
//!   first thing in the page's content, under a label that is text and the
//!   heading `recording_title`;
//! - the README and the server crate's README carry the heading and the
//!   notice word for word, with the link as a vcon-server.com address, in a
//!   GitHub alert block directly under their first paragraph (crates.io
//!   shows the block as a quotation);
//! - the base template shows a strip on every page, first in `main` under
//!   the header, with a link to the page, and links the page in the top
//!   navigation;
//! - the callout (the component `recording_law`) says the same in one
//!   place, and the page template shows it under the title of each page
//!   that sets `[extra] recording_law = true`: the pages of `POINT_OF_USE`,
//!   which tell a reader to store, copy or move conversations, and no
//!   other;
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
const BASE: &str = "website/templates/base.html";
const PAGE_TEMPLATE: &str = "website/templates/page.html";
const COMPONENTS: &str = "website/templates/components.html";
const PAGE: &str = "website/content/docs/recording-law.md";
const DOCS: &str = "website/content/docs";
/// The page, as the notice links it.
const PAGE_LINK: &str = "(@/docs/recording-law.md)";
/// The page, as a template links it.
const PAGE_URL: &str = "{{ get_url(path='@/docs/recording-law.md') }}";
/// The page, as the READMEs link it.
const SITE_LINK: &str = "(https://vcon-server.com/docs/recording-law/)";
/// The READMEs that carry the notice: the repository's, which GitHub
/// shows, and the server crate's, which crates.io shows.
const READMES: [&str; 2] = ["README.md", "crates/vcon-server/README.md"];

/// What the notice is there to say, each in the words it uses. The detail
/// (consent, notice, a lawful basis, retention, erasure) is the page's.
const NOTICE_SAYS: [(&str, &str); 3] = [
    ("is regulated", "that recording and keeping are regulated"),
    ("you are responsible for determining", "who is responsible"),
    ("It is not legal advice.", "that it is not legal advice"),
];

/// The most words the notice may have: a phone's first screen holds the
/// header, the strip, the notice's heading and this much text.
const NOTICE_WORDS: usize = 70;

/// What the strip on every page says, in the words it uses.
const STRIP_SAYS: [&str; 2] = [
    "is regulated.",
    "You are responsible for making sure yours is lawful:",
];

/// What the callout says, in the words it uses.
const CALLOUT_SAYS: [&str; 4] = [
    "Check that you may record and keep these conversations.",
    "is regulated",
    "you are responsible for determining",
    "It is not legal advice.",
];

/// The documentation pages that tell a reader to store conversations, to
/// send them to the server, or to copy or move what is stored: each shows
/// the callout under its title. A page added to the site that does one of
/// those is added here and sets `[extra] recording_law = true`.
const POINT_OF_USE: [&str; 18] = [
    // Putting the server in place and storing the first conversation.
    "install.md",
    "getting-started.md",
    "first-vcon.md",
    "container.md",
    // Sending conversations to it.
    "sipnab.md",
    "producers.md",
    "storing-vcons.md",
    "http-api.md",
    "clients.md",
    "vcon-client.md",
    "libvcon.md",
    "mcp.md",
    // A recording's signal and its speaker.
    "voice-signal.md",
    // How long they are kept, and where copies of them go.
    "retention-and-holds.md",
    "backup-and-restore.md",
    "export-parquet.md",
    "parquet-storage.md",
    "s3-storage.md",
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

/// Whether the `[extra]` key `key` of a page's TOML front matter is `true`.
fn extra_flag(page: &str, key: &str) -> bool {
    let table = page
        .strip_prefix("+++\n")
        .and_then(|rest| rest.find("\n+++").map(|end| &rest[..end]))
        .and_then(|front| front.parse::<toml::Table>().ok());
    table
        .as_ref()
        .and_then(|t| t.get("extra")?.as_table()?.get(key)?.as_bool())
        .unwrap_or(false)
}

/// `template` without its `{# ... #}` comments.
fn uncommented(template: &str) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(at) = rest.find("{#") {
        out.push_str(&rest[..at]);
        rest = rest[at..]
            .find("#}")
            .map_or("", |end| &rest[at + end + 2..]);
    }
    out.push_str(rest);
    out
}

/// The element that opens at the first `open` in `text`, up to its `close`.
fn element<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let rest = &text[text.find(open)?..];
    Some(&rest[..rest.find(close)? + close.len()])
}

/// What is wrong with the home page's notice on recording law and the
/// template that shows it.
fn notice_findings(home: &str, template: &str) -> Vec<String> {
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
    let words = notice.split_whitespace().count();
    if words > NOTICE_WORDS {
        found.push(format!(
            "the notice has {words} words, more than {NOTICE_WORDS}"
        ));
    }
    // In a note of its own, the first element of the page's content, so
    // before the hero.
    let template = uncommented(template);
    let content = template
        .split_once("{% block content %}")
        .map_or("", |(_, content)| content);
    let hero = content.find("<section class=\"hero\">");
    let first = content.find('<');
    let note = element(content, "<aside", "</aside>")
        .filter(|_| content.find("<aside") < hero && content.find("<aside") == first);
    match note {
        None => found.push(
            "the home template's content does not open with a note, before the hero".to_owned(),
        ),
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
            if !note.contains("Important</p>") {
                found.push("the note has no label in text, \"Important\"".to_owned());
            }
            if !note.contains("{{ x.recording_notice | markdown(inline=true) | safe }}") {
                found.push("the note does not render x.recording_notice".to_owned());
            }
            if note.contains("<button") {
                found.push("the note has a button: it is not to be dismissed".to_owned());
            }
        }
    }
    found
}

/// The first GitHub alert block of a README: where it starts, and its text
/// without the `>` that opens each line and without the `[!WARNING]` or
/// `[!IMPORTANT]` line.
fn alert_block(readme: &str) -> Option<(usize, String)> {
    let start = ["> [!WARNING]\n", "> [!IMPORTANT]\n"]
        .iter()
        .filter_map(|open| readme.find(open))
        .min()?;
    let text: Vec<&str> = readme[start..]
        .lines()
        .skip(1)
        .map_while(|line| line.strip_prefix('>'))
        .collect();
    Some((start, text.join("\n")))
}

/// How many paragraphs of prose `text` holds: runs of lines that are not a
/// heading, markup, or a line of badges.
fn prose_paragraphs(text: &str) -> usize {
    text.split("\n\n")
        .filter(|block| {
            let first = block.trim_start();
            !first.is_empty()
                && !first.starts_with('#')
                && !first.starts_with('<')
                && !first.starts_with("[![")
        })
        .count()
}

/// What is wrong with the copy of the notice in the README `name`: the
/// heading and the notice, word for word, are the whole of an alert block
/// that stands directly under the README's first paragraph.
fn readme_findings(home: &str, name: &str, readme: &str) -> Vec<String> {
    let title = extra(home, "recording_title").unwrap_or_default();
    let notice = extra(home, "recording_notice").unwrap_or_default();
    let copy = format!("**{title}.** {}", notice.replace(PAGE_LINK, SITE_LINK));
    let Some((start, block)) = alert_block(readme) else {
        return vec![format!(
            "{name} has no alert block (`> [!WARNING]`) for the notice"
        )];
    };
    let mut found = Vec::new();
    if squeeze(&block) != squeeze(&copy) {
        found.push(format!(
            "{name}'s alert block is not the title and the notice, word for word"
        ));
    }
    let before = &readme[..start];
    if prose_paragraphs(before) != 1 || before.contains("\n## ") || !before.starts_with("# ") {
        found.push(format!(
            "{name}'s alert block is not directly under its title and first paragraph"
        ));
    }
    found
}

/// What is wrong with the base template: the strip every page shows, and
/// the link in the top navigation.
fn strip_findings(base: &str) -> Vec<String> {
    let base = uncommented(base);
    let mut found = Vec::new();
    let nav = element(&base, "<nav class=\"top-nav\"", "</nav>").unwrap_or_default();
    if !nav.contains(&format!("<a href=\"{PAGE_URL}\">Recording law</a>")) {
        found.push("the top navigation does not link the page as \"Recording law\"".to_owned());
    }
    // First in main, under the header, before the page's own content.
    let main = base
        .split_once("</header>")
        .and_then(|(_, rest)| rest.split_once("<main id=\"main\">"))
        .and_then(|(_, main)| main.split_once("{% block content %}"))
        .map_or("", |(before, _)| before);
    let strip = element(main, "<p class=\"legal-strip\"", "</p>")
        .filter(|_| main.find("<p class=\"legal-strip\"") == main.find('<'));
    let Some(strip) = strip else {
        found.push(
            "the base template has no strip first in main, before the page's content".to_owned(),
        );
        return found;
    };
    let tag = strip.split('>').next().unwrap_or_default();
    if !tag.contains("role=\"note\"") || !tag.contains("aria-label=\"Recording law\"") {
        found.push("the strip is not a note named \"Recording law\"".to_owned());
    }
    for words in STRIP_SAYS {
        if !strip.contains(words) {
            found.push(format!("the strip does not say {words:?}"));
        }
    }
    if !strip.contains(&format!(
        "<a href=\"{PAGE_URL}\">Recording law by jurisdiction</a>"
    )) {
        found.push("the strip does not link the page".to_owned());
    }
    if strip.contains("<button") {
        found.push("the strip has a button: it is not to be dismissed".to_owned());
    }
    found
}

/// What is wrong with the callout: the component that holds its words, and
/// the page template that shows it.
fn callout_findings(components: &str, page_template: &str) -> Vec<String> {
    let mut found = Vec::new();
    match element(
        components,
        "{% component recording_law() %}",
        "{% endcomponent recording_law %}",
    ) {
        None => found.push("components.html has no component recording_law".to_owned()),
        Some(callout) => {
            if !callout.contains("role=\"note\"") {
                found.push("the callout's element does not have role=\"note\"".to_owned());
            }
            if !callout.contains("Important</p>") {
                found.push("the callout has no label in text, \"Important\"".to_owned());
            }
            for words in CALLOUT_SAYS {
                if !callout.contains(words) {
                    found.push(format!("the callout does not say {words:?}"));
                }
            }
            if !callout.contains(&format!("<a href=\"{PAGE_URL}\">")) {
                found.push("the callout does not link the page".to_owned());
            }
        }
    }
    // Under the title and above the table of contents, which can be longer
    // than a screen.
    let shown = "{% if page.extra.recording_law %}{{ <recording_law /> }}{% endif %}";
    let at = page_template.find(shown);
    let title = page_template.find("<h1>");
    let toc = page_template.find("class=\"toc\"");
    if at.is_none() || at < title || toc.is_some_and(|toc| at > Some(toc)) {
        found.push(
            "page.html does not show the callout under the title, above the contents".to_owned(),
        );
    }
    found
}

/// The pages under `website/content/docs` that set `recording_law = true`,
/// by file name, sorted; and every content file that calls the component
/// itself, which would be a second place for its words.
fn pages_with_the_callout() -> (Vec<String>, Vec<String>) {
    let (mut flagged, mut called) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(root().join(DOCS)).expect("read the docs directory") {
        let path = entry.expect("an entry").path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned();
        if !name.ends_with(".md") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read a page");
        if extra_flag(&text, "recording_law") {
            flagged.push(name.clone());
        }
        if text.contains("<recording_law") {
            called.push(name);
        }
    }
    flagged.sort();
    called.sort();
    (flagged, called)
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
    let found = notice_findings(&read(HOME), &read(TEMPLATE));
    assert!(found.is_empty(), "the notice on recording law: {found:#?}");
}

#[test]
fn each_readme_carries_the_notice_in_an_alert_block_under_its_first_paragraph() {
    let home = read(HOME);
    for name in READMES {
        let found = readme_findings(&home, name, &read(name));
        assert!(found.is_empty(), "{name}: {found:#?}");
    }
}

#[test]
fn every_page_shows_the_strip_and_the_top_navigation_links_the_page() {
    let found = strip_findings(&read(BASE));
    assert!(found.is_empty(), "{BASE}: {found:#?}");
}

#[test]
fn the_callout_says_what_it_must_and_stands_under_a_page_title() {
    let found = callout_findings(&read(COMPONENTS), &read(PAGE_TEMPLATE));
    assert!(found.is_empty(), "the callout on recording law: {found:#?}");
}

#[test]
fn the_pages_that_store_or_copy_conversations_show_the_callout() {
    let (flagged, called) = pages_with_the_callout();
    let mut listed: Vec<String> = POINT_OF_USE.iter().map(|p| (*p).to_owned()).collect();
    listed.sort();
    assert_eq!(
        flagged, listed,
        "the pages that set recording_law = true are the pages of POINT_OF_USE"
    );
    assert!(
        called.is_empty(),
        "a page shows the callout by its front matter, never by calling the component: {called:?}"
    );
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

const GOOD_NOTICE: &str = "Recording is regulated. If you run it, you are responsible for determining it is lawful. [Law](@/docs/recording-law.md) lists the rules. It is not legal advice.";
const GOOD_TEMPLATE: &str = "{% extends \"base.html\" %}\n{% block content %}\n{% set x = section.extra %}\n{# The note, <first>. #}\n<aside class=\"x\" role=\"note\" aria-labelledby=\"legal-notice-title\">\n  <p class=\"l\">{{ <icon name=\"alert\" /> }}Important</p>\n  <h2 id=\"legal-notice-title\">{{ x.recording_title }}</h2>\n  <p>{{ x.recording_notice | markdown(inline=true) | safe }}</p>\n</aside>\n<section class=\"hero\">\n</section>\n<section class=\"intro home-section\">\n</section>\n{% endblock content %}\n";

fn home_with(notice: &str) -> String {
    format!(
        "+++\ntitle = \"t\"\n[extra]\nrecording_title = \"Check\"\nrecording_notice = \"{notice}\"\n+++\n\nBody.\n"
    )
}

/// A README with the notice in an alert block under its first paragraph.
fn readme_with(notice: &str) -> String {
    let copy = notice.replace(PAGE_LINK, SITE_LINK);
    format!(
        "# x\n\n<picture>\n  <img src=\"a.svg\">\n</picture>\n\n[![CI](a)](b)\n[![C](c)](d)\n\nA server that\nstores vCons.\n\n> [!WARNING]\n> **Check.** {copy}\n\nMore.\n\n## Install\n"
    )
}

#[test]
fn a_notice_shown_first_in_a_note_passes() {
    let found = notice_findings(&home_with(GOOD_NOTICE), GOOD_TEMPLATE);
    assert!(found.is_empty(), "the good notice: {found:#?}");
}

#[test]
fn a_home_page_without_the_notice_is_refused() {
    let home = "+++\ntitle = \"t\"\n[extra]\nrecording_title = \"Check\"\n+++\n";
    assert_eq!(
        notice_findings(home, GOOD_TEMPLATE),
        ["the home page has no recording_title or no recording_notice"],
        "a home page whose front matter lacks the notice"
    );
}

#[test]
fn a_notice_that_does_not_link_the_page_or_name_the_operator_is_refused() {
    let notice = GOOD_NOTICE
        .replace(PAGE_LINK, "(@/docs/security.md)")
        .replace("you are responsible for determining", "someone determines");
    assert_eq!(
        notice_findings(&home_with(&notice), GOOD_TEMPLATE),
        [
            "the notice does not say who is responsible (\"you are responsible for determining\")",
            "the notice does not link (@/docs/recording-law.md)",
        ],
        "each missing part is named"
    );
}

#[test]
fn a_notice_too_long_for_a_first_screen_is_refused() {
    let notice = format!("{GOOD_NOTICE}{}", " More words follow.".repeat(20));
    assert_eq!(
        notice_findings(&home_with(&notice), GOOD_TEMPLATE),
        ["the notice has 84 words, more than 70"],
        "a notice of 24 words and 60 more"
    );
}

#[test]
fn a_note_that_lacks_a_part_is_refused() {
    let bare = GOOD_TEMPLATE
        .replace("<aside class=\"x\" role=\"note\"", "<aside class=\"x\"")
        .replace("Important</p>", "</p>")
        .replace(
            "{{ x.recording_notice | markdown(inline=true) | safe }}",
            "<button>Dismiss</button>",
        );
    assert_eq!(
        notice_findings(&home_with(GOOD_NOTICE), &bare),
        [
            "the note's element does not have role=\"note\"",
            "the note has no label in text, \"Important\"",
            "the note does not render x.recording_notice",
            "the note has a button: it is not to be dismissed",
        ],
        "each fault of the note is named"
    );
}

#[test]
fn a_note_that_is_not_first_on_the_page_is_refused() {
    let refused = ["the home template's content does not open with a note, before the hero"];
    let (note, rest) = GOOD_TEMPLATE
        .split_once("<aside")
        .map(|(before, after)| {
            let (note, rest) = after.split_once("</aside>\n").expect("the note ends");
            (format!("<aside{note}</aside>\n"), format!("{before}{rest}"))
        })
        .expect("the template has a note");
    let under_the_hero = rest.replace(
        "<section class=\"intro",
        &format!("{note}<section class=\"intro"),
    );
    assert_eq!(
        notice_findings(&home_with(GOOD_NOTICE), &under_the_hero),
        refused,
        "a note under the hero"
    );
    let after_a_line = GOOD_TEMPLATE.replace("<aside", "<p>Welcome.</p>\n<aside");
    assert_eq!(
        notice_findings(&home_with(GOOD_NOTICE), &after_a_line),
        refused,
        "a note with a paragraph above it"
    );
    assert_eq!(
        notice_findings(&home_with(GOOD_NOTICE), &rest),
        refused,
        "a template with no note"
    );
}

#[test]
fn a_readme_with_the_alert_block_under_its_first_paragraph_passes() {
    let found = readme_findings(&home_with(GOOD_NOTICE), "R", &readme_with(GOOD_NOTICE));
    assert!(found.is_empty(), "the good README: {found:#?}");
    let wrapped = readme_with(GOOD_NOTICE).replace(" If you run it,", "\n> If you run it,");
    let found = readme_findings(&home_with(GOOD_NOTICE), "R", &wrapped);
    assert!(found.is_empty(), "a block over several lines: {found:#?}");
    let important = readme_with(GOOD_NOTICE).replace("[!WARNING]", "[!IMPORTANT]");
    let found = readme_findings(&home_with(GOOD_NOTICE), "R", &important);
    assert!(found.is_empty(), "an IMPORTANT block: {found:#?}");
}

#[test]
fn a_readme_without_the_block_or_with_other_words_is_refused() {
    let home = home_with(GOOD_NOTICE);
    let plain = readme_with(GOOD_NOTICE).replace("> [!WARNING]\n> ", "");
    assert_eq!(
        readme_findings(&home, "R", &plain),
        ["R has no alert block (`> [!WARNING]`) for the notice"],
        "the notice as a plain paragraph"
    );
    let other = readme_with(GOOD_NOTICE).replace("you are responsible", "someone is responsible");
    assert_eq!(
        readme_findings(&home, "R", &other),
        ["R's alert block is not the title and the notice, word for word"],
        "other words"
    );
    let longer = readme_with(GOOD_NOTICE).replace("\n\nMore.", "\n> And more.\n\nMore.");
    assert_eq!(
        readme_findings(&home, "R", &longer),
        ["R's alert block is not the title and the notice, word for word"],
        "a block that holds more than the notice"
    );
}

#[test]
fn a_readme_with_the_block_further_down_is_refused() {
    let home = home_with(GOOD_NOTICE);
    let refused = ["R's alert block is not directly under its title and first paragraph"];
    let second =
        readme_with(GOOD_NOTICE).replace("\n\n> [!WARNING]", "\n\nA status.\n\n> [!WARNING]");
    assert_eq!(
        readme_findings(&home, "R", &second),
        refused,
        "a block under the second paragraph"
    );
    let on_top = readme_with(GOOD_NOTICE).replace("A server that\nstores vCons.\n\n", "");
    assert_eq!(
        readme_findings(&home, "R", &on_top),
        refused,
        "a block above the first paragraph"
    );
    let block = "> [!WARNING]\n> **Check.** ";
    let moved = readme_with(GOOD_NOTICE);
    let (head, tail) = moved.split_once(block).expect("the block");
    let (text, tail) = tail.split_once("\n\n").expect("the block ends");
    let under_a_heading = format!("{head}{tail}\n{block}{text}\n");
    assert_eq!(
        readme_findings(&home, "R", &under_a_heading),
        refused,
        "a block under a section heading"
    );
}

#[test]
fn the_paragraph_counter_leaves_out_headings_markup_and_badges() {
    assert_eq!(
        prose_paragraphs("# x\n\n<picture>\n  <img>\n</picture>\n\n[![a](b)](c)\n\nOne\nline.\n\n"),
        1,
        "the title, the logo and the badges are not prose"
    );
    assert_eq!(prose_paragraphs("# x\n\n"), 0, "a title alone");
    assert_eq!(prose_paragraphs("# x\n\nOne.\n\nTwo.\n"), 2, "two");
}

const GOOD_BASE: &str = "<body>\n  <header class=\"top\">\n    <nav class=\"top-nav\" aria-label=\"Site\">\n      <a href=\"{{ get_url(path='@/docs/_index.md') }}\">Docs</a>\n      <a href=\"{{ get_url(path='@/docs/recording-law.md') }}\">Recording law</a>\n    </nav>\n  </header>\n  <main id=\"main\">\n    {# The strip, <first>. #}\n    <p class=\"legal-strip\" role=\"note\" aria-label=\"Recording law\">{{ <icon name=\"alert\" /> }}<span>Recording is regulated. You are responsible for making sure yours is lawful: <a href=\"{{ get_url(path='@/docs/recording-law.md') }}\">Recording law by jurisdiction</a>.</span></p>\n    <div class=\"page\">\n    {% block content %}{% endblock content %}\n    </div>\n  </main>\n</body>\n";

#[test]
fn a_base_template_with_the_strip_and_the_link_passes() {
    let found = strip_findings(GOOD_BASE);
    assert!(found.is_empty(), "the good base template: {found:#?}");
}

#[test]
fn a_base_template_without_the_strip_or_the_link_is_refused() {
    let (head, tail) = GOOD_BASE
        .split_once("    <p class=\"legal-strip\"")
        .expect("a strip");
    let (strip, tail) = tail.split_once("</p>\n").expect("the strip ends");
    let none = format!("{head}{tail}").replace(">Recording law</a>", ">Law</a>");
    assert_eq!(
        strip_findings(&none),
        [
            "the top navigation does not link the page as \"Recording law\"",
            "the base template has no strip first in main, before the page's content",
        ],
        "no strip, and the link under another name"
    );
    let refused = ["the base template has no strip first in main, before the page's content"];
    let strip = format!("    <p class=\"legal-strip\"{strip}</p>\n");
    let after_content = format!("{head}{tail}").replace("  </main>", &format!("{strip}  </main>"));
    assert_eq!(
        strip_findings(&after_content),
        refused,
        "a strip under the page's content"
    );
    let inside = format!("{head}{tail}").replace(
        "    <div class=\"page\">\n",
        &format!("    <div class=\"page\">\n{strip}"),
    );
    assert_eq!(
        strip_findings(&inside),
        refused,
        "a strip inside the page's container, which is not as wide as the window"
    );
}

#[test]
fn a_strip_that_lacks_a_part_is_refused() {
    let bare = GOOD_BASE
        .replace(" role=\"note\" aria-label=\"Recording law\"", "")
        .replace("You are responsible for making sure", "Make sure")
        .replace(
            ">Recording law by jurisdiction</a>",
            ">here</a> <button>Close</button>",
        );
    assert_eq!(
        strip_findings(&bare),
        [
            "the strip is not a note named \"Recording law\"",
            "the strip does not say \"You are responsible for making sure yours is lawful:\"",
            "the strip does not link the page",
            "the strip has a button: it is not to be dismissed",
        ],
        "each fault of the strip is named"
    );
}

const GOOD_COMPONENTS: &str = "{% component recording_law() %}\n<aside class=\"x\" role=\"note\">\n  <p>{{ <icon name=\"alert\" /> }}Important</p>\n  <p><strong>Check that you may record and keep these conversations.</strong> It is regulated, and you are responsible for determining that yours is lawful. <a href=\"{{ get_url(path='@/docs/recording-law.md') }}\">The law</a>. It is not legal advice.</p>\n</aside>\n{% endcomponent recording_law %}\n";
const GOOD_PAGE_TEMPLATE: &str = "<header>\n  <h1>{{ page.title }}</h1>\n  {% if page.extra.recording_law %}{{ <recording_law /> }}{% endif %}\n</header>\n<nav class=\"toc\"></nav>\n{{ <prose html={page.content} /> }}\n";

#[test]
fn a_callout_with_every_part_under_the_title_passes() {
    let found = callout_findings(GOOD_COMPONENTS, GOOD_PAGE_TEMPLATE);
    assert!(found.is_empty(), "the good callout: {found:#?}");
}

#[test]
fn a_callout_that_lacks_a_part_is_refused() {
    let bare = GOOD_COMPONENTS
        .replace(" role=\"note\"", "")
        .replace("Important</p>", "</p>")
        .replace("you are responsible for determining", "someone determines")
        .replace("@/docs/recording-law.md", "@/docs/security.md");
    assert_eq!(
        callout_findings(&bare, GOOD_PAGE_TEMPLATE),
        [
            "the callout's element does not have role=\"note\"",
            "the callout has no label in text, \"Important\"",
            "the callout does not say \"you are responsible for determining\"",
            "the callout does not link the page",
        ],
        "each fault of the callout is named"
    );
    assert_eq!(
        callout_findings("", GOOD_PAGE_TEMPLATE),
        ["components.html has no component recording_law"],
        "no component"
    );
}

#[test]
fn a_callout_under_the_contents_or_not_shown_is_refused() {
    let refused = ["page.html does not show the callout under the title, above the contents"];
    let shown = "  {% if page.extra.recording_law %}{{ <recording_law /> }}{% endif %}\n";
    let without = GOOD_PAGE_TEMPLATE.replace(shown, "");
    assert_eq!(
        callout_findings(GOOD_COMPONENTS, &without),
        refused,
        "a template that never shows it"
    );
    let under = format!("{without}{shown}");
    assert_eq!(
        callout_findings(GOOD_COMPONENTS, &under),
        refused,
        "a callout under the table of contents"
    );
    let above = format!("{shown}{without}");
    assert_eq!(
        callout_findings(GOOD_COMPONENTS, &above),
        refused,
        "a callout above the title"
    );
}

#[test]
fn the_flag_reader_takes_true_only() {
    let page = |extra: &str| format!("+++\ntitle = \"t\"\n[extra]\n{extra}+++\n\nBody.\n");
    assert!(
        extra_flag(&page("recording_law = true\n"), "recording_law"),
        "true"
    );
    assert!(
        !extra_flag(&page("recording_law = false\n"), "recording_law"),
        "false"
    );
    assert!(
        !extra_flag(&page("recording_law = \"true\"\n"), "recording_law"),
        "a string is not the flag"
    );
    assert!(!extra_flag(&page(""), "recording_law"), "no key");
    assert!(
        !extra_flag("No front matter.\n", "recording_law"),
        "no front matter"
    );
}

#[test]
fn the_comment_remover_and_the_element_reader_read_templates() {
    assert_eq!(
        uncommented("a{# <b> #}c{# d\n e #}f"),
        "acf",
        "each comment is taken out"
    );
    assert_eq!(
        uncommented("a{# never closed"),
        "a",
        "an open comment ends the text"
    );
    assert_eq!(
        element(
            "x <p class=\"a\">one</p> <p>two</p>",
            "<p class=\"a\"",
            "</p>"
        ),
        Some("<p class=\"a\">one</p>"),
        "the first element that opens so"
    );
    assert_eq!(
        element("x <p>", "<p", "</p>"),
        None,
        "an element never closed"
    );
}

#[test]
fn the_alert_reader_takes_the_block_without_its_markers() {
    assert_eq!(
        alert_block("# x\n\nOne.\n\n> [!WARNING]\n> **T.** a\n> b\n\nMore.\n"),
        Some((11, " **T.** a\n b".to_owned())),
        "the lines of the block, without the line that names its kind"
    );
    assert_eq!(
        alert_block("# x\n\n> A quotation.\n"),
        None,
        "a plain quotation"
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
