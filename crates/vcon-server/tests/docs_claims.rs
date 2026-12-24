// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Statements of the pages that the program or the repository decides, held
//! to it: which commands run alone, what a backup leaves out, how many fuzz
//! targets there are, which PostgreSQL the test recipe starts, and which
//! pages CI runs from top to bottom.

use std::path::PathBuf;

use vcon_server::datadir::{Sharing, Work};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    let path = root().join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The text with every run of white space made one space.
fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every kind of work, with the name its command has on the pages.
const WORK: &[(Work, &str)] = &[
    (Work::Serve, "serve"),
    (Work::TenantCreate, "tenant create"),
    (Work::TenantList, "tenant list"),
    (Work::TenantSetRetention, "tenant set-"),
    (Work::TenantRemove, "tenant remove"),
    (Work::TenantSetMetadata, "tenant set-"),
    (Work::TenantLimits, "tenant limits"),
    (Work::TenantRecount, "tenant recount"),
    (Work::TenantSetRoleCap, "tenant set-"),
    (Work::TenantRoleCap, "tenant role-cap"),
    (Work::ExportParquet, "export parquet"),
    (Work::KeyCreate, "key create"),
    (Work::KeyList, "key list"),
    (Work::KeyRevoke, "key revoke"),
    (Work::UserAdd, "user"),
    (Work::UserList, "user"),
    (Work::UserDeactivate, "user"),
    (Work::MembershipGrant, "membership"),
    (Work::MembershipRevoke, "membership"),
    (Work::RekeyTenant, "rekey tenant"),
    (Work::RekeyMaster, "rekey master"),
    (Work::AuditExport, "audit export"),
    (Work::AuditVerify, "audit verify"),
    (Work::AuditErasuresMissing, "audit erasures-missing"),
    (Work::Check, "check"),
    (Work::Recheck, "recheck"),
    (Work::Backup, "backup"),
    (Work::StorageMoveObjects, "storage move-objects"),
    (Work::CatalogMove, "catalog move"),
];

/// The commands that share the data directory as `sharing`, by name.
fn commands(sharing: Sharing) -> impl Iterator<Item = &'static str> {
    WORK.iter()
        .filter(move |(work, _)| work.sharing() == sharing)
        .map(|(_, name)| *name)
}

/// The operations page names every command that runs alone in the sentence
/// about them, and every other one in the sentence after it.
#[test]
fn the_operations_page_puts_each_command_on_its_side() {
    let page = squeeze(&read("website/content/docs/operations.md"));
    let from = page
        .find("run alone: `tenant create`")
        .expect("the sentence");
    let turn = from + page[from..].find("The others that open").expect("the next");
    let end = turn + page[turn..].find("run beside the server").expect("its end");
    let (alone, beside) = (&page[from..turn], &page[turn..end]);
    for name in commands(Sharing::Alone) {
        assert!(
            alone.contains(&format!("`{name}`")),
            "{name} runs alone: {alone}"
        );
    }
    for name in commands(Sharing::Beside) {
        // The tenant, key, user and membership commands are named by kind.
        let kind = name.split(' ').next().expect("a word");
        assert!(
            beside.contains(&format!("`{name}`")) || beside.contains(&format!("`{kind}`")),
            "{name} runs beside a server: {beside}"
        );
        assert!(
            !alone.contains(&format!("`{name}`")),
            "{name} is not among those that run alone"
        );
    }
}

/// The table of the PostgreSQL page does the same, but for the two commands
/// that are refused there.
#[test]
fn the_postgresql_page_puts_each_command_on_its_side() {
    let page = read("website/content/docs/postgres-catalog.md");
    let row = |how: &str| {
        page.lines()
            .find(|line| line.starts_with("| `tenant ") && line.contains(how))
            .unwrap_or_else(|| panic!("the table has a row of commands that run {how}"))
    };
    let (beside, alone) = (row("| beside a server and"), row("| alone |"));
    for (sharing, row, other) in [
        (Sharing::Beside, beside, alone),
        (Sharing::Alone, alone, beside),
    ] {
        for name in commands(sharing) {
            if ["backup", "storage move-objects"].contains(&name) {
                continue;
            }
            assert!(row.contains(&format!("`{name}")), "{name}: {row}");
            assert!(!other.contains(&format!("`{name}`")), "{name}: {other}");
        }
    }
}

/// What `backup` leaves out on purpose is named to the operator.
#[test]
fn the_operations_page_names_what_a_backup_leaves_out() {
    let page = read("website/content/docs/operations.md");
    for name in vcon_server::tenants::LEFT_OUT {
        // SQLite's side files and a write cut off are named by their kind.
        if name.ends_with("-wal") || name.ends_with("-shm") || name.ends_with(".tmp") {
            continue;
        }
        assert!(page.contains(&format!("`{name}`")), "{name} is named");
    }
}

#[test]
fn the_assurance_case_counts_the_fuzz_targets() {
    const WORDS: [&str; 21] = [
        "No",
        "One",
        "Two",
        "Three",
        "Four",
        "Five",
        "Six",
        "Seven",
        "Eight",
        "Nine",
        "Ten",
        "Eleven",
        "Twelve",
        "Thirteen",
        "Fourteen",
        "Fifteen",
        "Sixteen",
        "Seventeen",
        "Eighteen",
        "Nineteen",
        "Twenty",
    ];
    let targets = std::fs::read_dir(root().join("fuzz/fuzz_targets"))
        .expect("the fuzz targets")
        .filter(|e| {
            e.as_ref()
                .is_ok_and(|e| e.path().extension().is_some_and(|x| x == "rs"))
        })
        .count();
    let claim = format!("- {} fuzz targets,", WORDS[targets]);
    assert!(
        read("website/content/docs/assurance-case.md").contains(&claim),
        "the page says {claim:?}"
    );
}

/// The recipe of the development page starts the PostgreSQL that CI tests
/// with: the server refuses the release before it.
#[test]
fn the_development_page_starts_the_postgresql_ci_tests_with() {
    let page = read("website/content/docs/development.md");
    let image = page
        .lines()
        .find_map(|line| line.strip_prefix("image=public.ecr.aws/docker/library/postgres@"))
        .and_then(|rest| rest.split_whitespace().next())
        .expect("the recipe names an image by its digest");
    let ci = read(".github/workflows/ci.yml");
    assert!(
        ci.contains(&format!(
            "image: public.ecr.aws/docker/library/postgres@{image}"
        )),
        "CI runs {image}"
    );
}

/// A page says that CI runs every one of its commands only when the runner
/// skips none.
#[test]
fn a_page_that_ci_skips_a_command_of_does_not_claim_every_command() {
    let mut wrong = Vec::new();
    for entry in std::fs::read_dir(root().join("website/content/docs")).expect("the docs") {
        let path = entry.expect("an entry").path();
        if path.extension().is_none_or(|e| e != "md") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("the page");
        let skips = text.contains("<!-- docs-test: skip ");
        const CLAIM: &str = "CI runs every command on this page";
        let text = squeeze(&text);
        // A sentence that names its exceptions is no such claim.
        let claims = text.find(CLAIM).is_some_and(|at| {
            let said: String = text[at..].chars().take(300).collect();
            !said.contains("except") && !said.contains("but for")
        });
        if skips && claims {
            wrong.push(path.file_name().expect("a name").to_owned());
        }
    }
    assert!(wrong.is_empty(), "these pages skip a command: {wrong:?}");
}
