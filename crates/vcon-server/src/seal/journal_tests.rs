// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Tests of the journal: the numbers of a series through restores, crashes
//! and lost files.

use time::macros::datetime;

use super::{
    Hex, History, Journal, JournalError, Last, Next, Path, PathBuf, Receipt, Refused, Root,
    Statement,
};
use crate::seal::manifest::{Place, STATEMENT_FORMAT};

/// Master key ids.
const K1: &str = "1111111111111111";
const K2: &str = "2222222222222222";
const K3: &str = "3333333333333333";
const FRESH: Hex<16> = Hex([7; 16]);

fn root(key: &str) -> Root {
    Root {
        backend: "file".to_owned(),
        key: key.to_owned(),
        mount: None,
        versions: Vec::new(),
    }
}

fn receipt(next: &Next, key: &str) -> Receipt {
    receipt_under(next, Some(root(key)))
}

fn receipt_under(next: &Next, root: Option<Root>) -> Receipt {
    let statement = Statement {
        format: STATEMENT_FORMAT.to_owned(),
        place: Place {
            backup: Hex([1; 16]),
            series: next.series,
            number: next.number,
            signer: Hex([4; 48]),
            previous: next.previous,
            claimed_at: datetime!(2027-01-01 00:00 UTC),
        },
        history: next.history,
        root,
        recipients: vec![Hex([1; 48])],
        chunks: 1,
        sealed_bytes: 100,
        sealed_sha384: Hex([3; 48]),
    };
    Receipt::new(statement.to_bytes(), vec![0xff, 0])
}

/// The place of a receipt's backup, as the admin log names it.
fn logged(receipt: &Receipt) -> Last {
    let statement = receipt.read().expect("a statement");
    Last::of(&statement.place, receipt.statement.as_bytes())
}

struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Fixture {
        Fixture {
            dir: tempfile::tempdir().expect("dir"),
        }
    }
    fn path(&self) -> PathBuf {
        Journal::beside(&self.dir.path().join("s.key"))
    }
    fn open(&self) -> Journal {
        Journal::open(&self.path()).expect("opens")
    }
    /// One backup from its number to its statement, the journal opened
    /// afresh as each run does.
    fn backup(&self, log: Option<Last>) -> (Next, Receipt) {
        let mut journal = self.open();
        let next = journal.reserve(log, FRESH).expect("a number");
        let made = receipt(&next, K1);
        journal.made(made.clone()).expect("kept");
        (next, made)
    }
}

#[test]
fn a_series_counts_up_and_each_backup_names_the_one_before() {
    let f = Fixture::new();
    let (first, one) = f.backup(None);
    assert_eq!(
        first,
        Next {
            series: FRESH,
            number: 1,
            previous: None,
            history: History::First,
        },
        "the first of a new series"
    );
    let (second, _) = f.backup(Some(logged(&one)));
    assert_eq!(
        second,
        Next {
            series: FRESH,
            number: 2,
            previous: Some(logged(&one).backup),
            history: History::Continues,
        },
        "the second"
    );
}

/// The accident of review finding H2: ten backups, a restore from number 7,
/// whose admin log names number 6. The next is number 11, not 7 again.
#[test]
fn a_restore_does_not_take_the_numbers_back() {
    let f = Fixture::new();
    let mut made: Vec<Receipt> = Vec::new();
    for _ in 0..10 {
        let (_, receipt) = f.backup(made.last().map(logged));
        made.push(receipt);
    }
    let (next, _) = f.backup(Some(logged(&made[5])));
    assert_eq!(
        (next.number, next.previous, next.history),
        (11, Some(logged(&made[9]).backup), History::LogBehind),
        "after number 10, and it says the log was behind"
    );
}

#[test]
fn a_backup_that_was_not_finished_uses_its_number_up() {
    let f = Fixture::new();
    let (_, one) = f.backup(None);
    let failed = f.open().reserve(Some(logged(&one)), FRESH).expect("taken");
    assert_eq!(failed.number, 2, "the one that fails");
    let (next, _) = f.backup(Some(logged(&one)));
    assert_eq!(
        (next.number, next.previous, next.history),
        (3, Some(logged(&one).backup), History::Continues),
        "number 2 is not given again, and number 1 is the one before"
    );
}

#[test]
fn a_series_whose_first_backup_failed_goes_on_with_its_first_finished_one() {
    let f = Fixture::new();
    f.open().reserve(None, FRESH).expect("taken");
    let (next, _) = f.backup(None);
    assert_eq!(
        (next.series, next.number, next.previous, next.history),
        (FRESH, 2, None, History::First),
        "none finished before it"
    );
}

/// A stop after the statement and before the admin log's record.
#[test]
fn a_log_that_missed_the_last_backup_is_said_to_be_behind() {
    let f = Fixture::new();
    let (_, one) = f.backup(None);
    f.backup(Some(logged(&one)));
    let (next, _) = f.backup(Some(logged(&one)));
    assert_eq!(
        (next.number, next.history),
        (3, History::LogBehind),
        "number 2 was made"
    );
}

/// An older copy of the journal lost numbers that were given out: going on
/// in its series could give one twice.
#[test]
fn a_journal_put_back_from_an_older_copy_begins_a_new_series() {
    let f = Fixture::new();
    let (_, one) = f.backup(None);
    let old = std::fs::read(f.path()).expect("the journal");
    let (_, two) = f.backup(Some(logged(&one)));
    std::fs::write(f.path(), old).expect("put back");
    let other = Hex([8; 16]);
    let next = f
        .open()
        .reserve(Some(logged(&two)), other)
        .expect("a number");
    assert_eq!(
        (next.series, next.number, next.previous, next.history),
        (other, 1, None, History::First),
        "the log names number 2, of which the journal knows nothing"
    );
    let after = f
        .open()
        .reserve(Some(logged(&two)), FRESH)
        .expect("a number");
    assert_eq!(
        (after.series, after.number),
        (other, 2),
        "and stays in it: the log's series is another now"
    );
}

/// A new signing key in the same directory goes on with the series, and the
/// list for `rekey master` with it.
#[test]
fn a_new_signing_key_beside_the_old_one_shares_the_journal() {
    let keys = Path::new("/var/lib/vcon-server-backup");
    assert_eq!(
        Journal::beside(&keys.join("signing-2027.key")),
        Journal::beside(&keys.join("signing-2028.key")),
        "one journal for the directory"
    );
}

#[test]
fn a_lost_journal_begins_a_new_series() {
    let f = Fixture::new();
    let (_, one) = f.backup(None);
    std::fs::remove_file(f.path()).expect("lost");
    let mut journal = f.open();
    let next = journal
        .reserve(Some(logged(&one)), Hex([8; 16]))
        .expect("a number");
    assert_eq!(
        (next.series, next.number, next.history),
        (Hex([8; 16]), 1, History::First),
        "nothing of the old series is claimed"
    );
}

#[test]
fn what_a_crash_left_of_a_line_is_taken_off() {
    let f = Fixture::new();
    f.backup(None);
    let whole = std::fs::read(f.path()).expect("the journal");
    f.open().reserve(None, FRESH).expect("a second line");
    let longer = std::fs::read(f.path()).expect("the journal");
    for cut in whole.len() + 1..longer.len() {
        std::fs::write(f.path(), &longer[..cut]).expect("cut");
        drop(f.open());
        assert!(
            std::fs::read(f.path()).expect("the journal") == whole,
            "cut at {cut}: only whole lines are left"
        );
    }
}

#[test]
fn a_line_that_is_whole_and_wrong_is_refused_by_its_number() {
    let f = Fixture::new();
    f.backup(None);
    let mut text = std::fs::read(f.path()).expect("the journal");
    text.extend_from_slice(b"{\"other\":1}\n");
    std::fs::write(f.path(), &text).expect("written");
    let error = Journal::open(&f.path()).expect_err("refused");
    assert!(matches!(error, JournalError::Line(_, 3, _)), "{error}");
    assert!(
        std::fs::read(f.path()).expect("the journal") == text,
        "and nothing is changed"
    );
}

#[test]
fn a_second_backup_at_the_same_time_is_refused() {
    let f = Fixture::new();
    let held = f.open();
    assert!(
        matches!(Journal::open(&f.path()), Err(JournalError::Busy(_))),
        "one at a time"
    );
    drop(held);
    assert!(Journal::open(&f.path()).is_ok(), "once it is free");
}

#[test]
fn a_journal_is_its_owners_alone_and_never_a_link() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    drop(f.open());
    let mode = std::fs::metadata(f.path())
        .expect("made")
        .permissions()
        .mode();
    assert_eq!(mode & 0o077, 0, "no one else reads it");
    std::fs::rename(f.path(), f.dir.path().join("real")).expect("moved");
    std::os::unix::fs::symlink(f.dir.path().join("real"), f.path()).expect("linked");
    assert!(
        matches!(Journal::open(&f.path()), Err(JournalError::Io(..))),
        "a link is not followed"
    );
}

/// H3: what giving up a root key makes unreadable.
#[test]
fn the_backups_that_need_a_root_key_are_listed() {
    let f = Fixture::new();
    let mut journal = f.open();
    for key in [K1, K2, K1] {
        let next = journal.reserve(None, FRESH).expect("a number");
        journal.made(receipt(&next, key)).expect("kept");
    }
    let numbers = |journal: &Journal, key: &str| -> Vec<u64> {
        journal
            .needing(&root(key))
            .map(|s| s.place.number)
            .collect()
    };
    assert_eq!(numbers(&journal, K1), [1, 3], "under the first key");
    drop(journal);
    let journal = f.open();
    assert_eq!(numbers(&journal, K2), [2], "read back from the file");
    assert!(numbers(&journal, K3).is_empty(), "under no other");
    // What is in a backup of files is not known: it may need any of them.
    let mut journal = journal;
    let next = journal.reserve(None, FRESH).expect("a number");
    journal.made(receipt_under(&next, None)).expect("kept");
    assert_eq!(numbers(&journal, K3), [4], "a backup of files");
    assert_eq!(
        journal.begins().map(|s| s.place.number),
        Some(1),
        "the list goes back to the first"
    );
}

#[test]
fn a_receipt_is_read_back_as_written_and_of_its_own_format_only() {
    let f = Fixture::new();
    let (_, receipt) = f.backup(None);
    let text = serde_json::to_string(&receipt).expect("JSON");
    let read: Receipt = serde_json::from_str(&text).expect("reads");
    assert_eq!(read, receipt, "the statement's bytes and the signature");
    let mut other = receipt;
    other.format = "vcon-server.backup-receipt/2".to_owned();
    assert!(
        matches!(other.read(), Err(Refused::Format("receipt", _))),
        "another format is named"
    );
}

/// The program of `backup seal` has the journal's descriptor from its start
/// until it runs.
#[test]
fn a_journal_is_free_once_it_is_dropped_whoever_else_has_its_descriptor() {
    let f = Fixture::new();
    let journal = f.open();
    let child = journal.file.try_clone().expect("as a child has it");
    drop(journal);
    drop(f.open());
    drop(child);
}
