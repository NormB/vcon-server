// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Tests of the manifest, the statement and the series.

use time::macros::datetime;

use super::{
    DataDirectory, Hex, History, Kind, Last, MANIFEST_FORMAT, Manifest, Place, Previous, Refused,
    Root, STATEMENT_FORMAT, Sha384, SourceEnd, Standing, Statement, Totals,
};

fn place(number: u64) -> Place {
    Place {
        backup: Hex([number as u8; 16]),
        series: Hex([7; 16]),
        number,
        signer: Hex([4; 48]),
        previous: (number > 1).then_some(Previous {
            number: number - 1,
            statement: Hex([9; 48]),
        }),
        claimed_at: datetime!(2027-01-01 00:00 UTC) + time::Duration::days(number as i64),
    }
}

fn totals() -> Totals {
    Totals {
        files: 3,
        dropped: 1,
        bytes: 12,
        list_sha384: Hex([5; 48]),
    }
}

fn manifest() -> Manifest {
    Manifest {
        format: MANIFEST_FORMAT.to_owned(),
        place: place(2),
        server_version: "0.7.0".to_owned(),
        kind: Kind::DataDirectory,
        data: Some(DataDirectory {
            catalog_version: 17,
            transit_address: None,
            tenants: 1,
            versions: 2,
            objects_from: None,
        }),
        source_end: SourceEnd::Files,
        files: 3,
        dropped: 1,
        bytes: 12,
        list_sha384: Hex([5; 48]),
    }
}

fn statement(place: Place) -> Statement {
    Statement {
        format: STATEMENT_FORMAT.to_owned(),
        history: match place.previous {
            None => History::First,
            Some(_) => History::Continues,
        },
        root: Some(Root {
            backend: "openbao-transit".to_owned(),
            key: "vcon-server".to_owned(),
            mount: Some("transit".to_owned()),
            versions: vec![1, 3],
        }),
        place,
        recipients: vec![Hex([1; 48]), Hex([2; 48])],
        chunks: 1,
        sealed_bytes: 100,
        sealed_sha384: Hex([3; 48]),
    }
}

#[test]
fn both_are_read_back_as_written() {
    let m = manifest();
    assert_eq!(
        Manifest::parse(&m.to_bytes(), &totals()),
        Ok(m),
        "the manifest"
    );
    let s = statement(place(1));
    assert_eq!(Statement::parse(&s.to_bytes()), Ok(s), "the statement");
}

/// T5: the manifest of one backup under the statement of another, or under
/// one that another signer made for the same bytes.
#[test]
fn a_manifest_belongs_to_one_statement_only() {
    let m = manifest();
    assert_eq!(m.belongs_to(&statement(place(2))), Ok(()), "its own");
    let changes: [fn(&mut Place); 6] = [
        |p| p.backup = Hex([0; 16]),
        |p| p.series = Hex([0; 16]),
        |p| p.number = 3,
        |p| p.previous = None,
        |p| p.signer = Hex([0; 48]),
        |p| p.claimed_at += time::Duration::seconds(1),
    ];
    for (n, change) in changes.iter().enumerate() {
        let mut other = place(2);
        change(&mut other);
        assert_eq!(
            m.belongs_to(&statement(other)),
            Err(Refused::TwoBackups),
            "field {n} differs"
        );
    }
}

#[test]
fn a_manifest_that_counts_other_files_is_refused() {
    let bytes = manifest().to_bytes();
    let changes: [fn(&mut Totals); 4] = [
        |t| t.files = 2,
        |t| t.dropped = 0,
        |t| t.bytes = 13,
        |t| t.list_sha384 = Hex([6; 48]),
    ];
    for (n, change) in changes.iter().enumerate() {
        let mut other = totals();
        change(&mut other);
        assert_eq!(
            Manifest::parse(&bytes, &other),
            Err(Refused::Totals),
            "count {n} differs"
        );
    }
}

#[test]
fn a_kind_without_its_data_part_is_refused() {
    let mut m = manifest();
    m.data = None;
    assert_eq!(
        Manifest::parse(&m.to_bytes(), &totals()),
        Err(Refused::Kind),
        "a data directory nothing is said of"
    );
    let mut m = manifest();
    m.kind = Kind::Files;
    assert_eq!(
        Manifest::parse(&m.to_bytes(), &totals()),
        Err(Refused::Kind),
        "plain files said to be a data directory"
    );
    let mut m = manifest();
    m.source_end = SourceEnd::NotChecked;
    assert_eq!(
        Manifest::parse(&m.to_bytes(), &totals()),
        Err(Refused::Kind),
        "a data directory is read from files"
    );
    let mut s = statement(place(2));
    s.root = None;
    assert_eq!(
        manifest().belongs_to(&s),
        Err(Refused::Kind),
        "a data directory whose statement names no root key"
    );
}

#[test]
fn another_format_is_named_whatever_else_it_holds() {
    let next = br#"{"format":"vcon-server.backup-statement/2","new":1}"#;
    assert_eq!(
        Statement::parse(next),
        Err(Refused::Format(
            "statement",
            "vcon-server.backup-statement/2".to_owned()
        )),
        "the version is what the reader is told"
    );
}

#[test]
fn unknown_missing_and_repeated_fields_are_refused() {
    let good = String::from_utf8(statement(place(1)).to_bytes()).expect("JSON");
    for bad in [
        good.replacen('{', r#"{"extra":1,"#, 1),
        good.replace(r#""chunks":1,"#, ""),
        good.replace(r#""chunks":1,"#, r#""chunks":1,"chunks":1,"#),
        good.replace(r#""number":1"#, r#""number":-1"#),
        good.replace("0707", "070G"),
        good.replace("0404", "040A"),
        good.replace(r#""number":1"#, r#""number":0"#),
        good.replace(r#""number":1"#, r#""number":1.0"#),
        good.replace(r#""number":1"#, r#""number":9007199254740992"#),
        good.replace(r#""previous":null,"#, ""),
        good.replace(r#""mount":"transit","#, ""),
        good.replace(r#""mount":"transit""#, r#""mount":"""#),
        good.replace(r#""key":"vcon-server""#, r#""key":"a\u001bb""#),
        good.replace("T00:00:00Z", "T00:00:00+00:00"),
        good.replace("T00:00:00Z", "T00:00:00.5Z"),
        good.replace("T00:00:00Z", "t00:00:00z"),
        format!("{good}{good}"),
        String::new(),
    ] {
        assert_ne!(bad, good, "the case changes something");
        assert!(
            matches!(
                Statement::parse(bad.as_bytes()),
                Err(Refused::Malformed(..))
            ),
            "{bad}"
        );
    }
    let highest = good.replace(r#""number":1"#, r#""number":9007199254740991"#);
    assert!(
        Statement::parse(highest.as_bytes()).is_ok(),
        "2^53 - 1 is the largest integer"
    );
}

/// H3: the statement names the key that must be kept, and exactly.
#[test]
fn a_root_key_is_named_as_its_backend_names_it() {
    let root = |backend: &str, key: &str, mount: Option<&str>, versions: &[u64]| Root {
        backend: backend.to_owned(),
        key: key.to_owned(),
        mount: mount.map(str::to_owned),
        versions: versions.to_vec(),
    };
    let id = "0123456789abcdef";
    for (root, named) in [
        (root("file", id, None, &[]), true),
        (root("vault-transit", "k", Some("transit"), &[1]), true),
        (root("openbao-transit", "k", Some("transit"), &[1, 3]), true),
        (root("file", "k", None, &[]), false),
        (root("file", id, Some("transit"), &[]), false),
        (root("file", id, None, &[1]), false),
        (root("openbao-transit", "k", None, &[1]), false),
        (root("openbao-transit", "k", Some("transit"), &[]), false),
        (root("openbao-transit", "k", Some("transit"), &[0]), false),
        (
            root("openbao-transit", "k", Some("transit"), &[3, 1]),
            false,
        ),
        (
            root("openbao-transit", "k", Some("transit"), &[1, 1]),
            false,
        ),
        (root("pkcs11", "k", None, &[]), false),
    ] {
        let mut s = statement(place(1));
        s.root = Some(root);
        let read = Statement::parse(&s.to_bytes());
        assert_eq!(read.is_ok(), named, "{:?}", s.root);
    }
}

#[test]
fn a_statement_that_contradicts_itself_about_its_series_is_refused() {
    let changes: [fn(&mut Statement); 4] = [
        |s| s.place.number = 1,
        |s| s.history = History::First,
        |s| s.place.previous = None,
        |s| s.place.previous.as_mut().expect("the second").number = 2,
    ];
    for (n, change) in changes.iter().enumerate() {
        let mut bad = statement(place(2));
        change(&mut bad);
        assert_eq!(
            Statement::parse(&bad.to_bytes()),
            Err(Refused::Series),
            "change {n}"
        );
    }
    let mut late = statement(place(1));
    late.place.number = 4;
    assert_eq!(
        Statement::parse(&late.to_bytes()).map(|s| s.place.number),
        Ok(4),
        "the first that was finished may have a later number"
    );
}

#[test]
fn a_log_record_names_the_last_backup_in_one_spelling() {
    let last = Last {
        series: Hex([7; 16]),
        backup: Previous {
            number: 12,
            statement: Hex([9; 48]),
        },
    };
    let text = last.to_string();
    assert_eq!(Last::parse(&text), Some(last), "read back");
    for bad in [
        text.replace("/12/", "/+12/"),
        text.replace("/12/", "/012/"),
        text.replace("/12/", "//"),
        format!("{text}/"),
        text[1..].to_owned(),
        String::new(),
    ] {
        assert_eq!(Last::parse(&bad), None, "{bad}");
    }
}

/// How `new` stands to `old`.
fn stands(new: &Statement, old: &Statement) -> Standing {
    Standing::of((new, &new.to_bytes()), (old, &old.to_bytes()))
}

/// T6: an older backup in place of a newer one.
#[test]
fn a_backup_stands_to_a_receipt_by_its_number_and_what_it_follows() {
    let old = statement(place(5));
    let hash = Sha384::of(&old.to_bytes());
    let made = |number, previous, statement_hash| {
        let mut place = place(number);
        place.previous = Some(Previous {
            number: previous,
            statement: statement_hash,
        });
        statement(place)
    };
    assert_eq!(stands(&old, &old), Standing::Same, "the receipt's own");
    for number in 1..5 {
        assert_eq!(
            stands(&statement(place(number)), &old),
            Standing::Older,
            "number {number} before 5"
        );
    }
    let other = Hex([0; 48]);
    for (new, standing, why) in [
        (made(6, 5, hash), Standing::Newer, "the next"),
        (made(8, 5, hash), Standing::Newer, "6 and 7 not finished"),
        (made(9, 8, other), Standing::Newer, "those between not seen"),
        (
            made(6, 5, other),
            Standing::Fork,
            "follows another number 5",
        ),
        (made(7, 4, other), Standing::Fork, "never heard of number 5"),
        (made(5, 4, other), Standing::Fork, "another number 5"),
    ] {
        assert_eq!(stands(&new, &old), standing, "{why}");
    }
    let mut elsewhere = place(9);
    elsewhere.series = Hex([0; 16]);
    assert_eq!(
        stands(&statement(elsewhere), &old),
        Standing::OtherSeries,
        "another series"
    );
}

/// A clock set back or forward changes nothing.
#[test]
fn no_clock_decides_how_a_backup_stands() {
    let old = statement(place(5));
    let mut early = place(9);
    early.claimed_at = datetime!(1999-01-01 00:00 UTC);
    assert_eq!(
        stands(&statement(early), &old),
        Standing::Newer,
        "a later number at an earlier time"
    );
    let mut late = place(4);
    late.claimed_at = datetime!(2099-01-01 00:00 UTC);
    assert_eq!(
        stands(&statement(late), &old),
        Standing::Older,
        "an earlier number at a later time"
    );
}

#[test]
fn only_a_backup_no_older_than_the_receipt_is_accepted() {
    for (standing, accepted) in [
        (Standing::Same, true),
        (Standing::Newer, true),
        (Standing::Older, false),
        (Standing::Fork, false),
        (Standing::OtherSeries, false),
    ] {
        assert_eq!(standing.is_accepted(), accepted, "{standing:?}");
    }
}
