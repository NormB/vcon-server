// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `Store::person_find`: every version kept is looked into or said to be
//! left out, call after call, and the log names nobody.

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{Value, json};
use time::OffsetDateTime;
use time::macros::datetime;
use vcon::read::{Inspection, Limits, inspect};

use super::person::{Bounds, LeftOut, Place, Standing, Walked};
use super::tests::{Fixture, fixture};
use crate::erasure::Request;
use crate::fs::Fs;
use crate::ids::VersionId;
use crate::person::{Person, Sure};
use crate::retention::Retention;
use crate::store::Created;

const T0: OffsetDateTime = datetime!(2026-10-23 12:00 UTC);
const NUMBER: &str = "+15555550101";

fn uuid(n: u32) -> String {
    format!("01a07da8-c2bb-83e5-b9a2-{n:012x}")
}

/// vCon `n`, whose one party has this number.
fn vcon(n: u32, tel: &str) -> (Inspection, Vec<u8>) {
    let body = serde_json::to_vec(&json!({
        "vcon": "0.4.0",
        "uuid": uuid(n),
        "created_at": "2026-10-23T12:00:00Z",
        "parties": [{"tel": tel}],
    }))
    .expect("JSON");
    let found = inspect(&body, None, &Limits::new(1 << 20), &BTreeSet::new()).expect("a vCon");
    (found, body)
}

fn at(f: &Fixture, minute: i64) {
    f.clock.set(T0 + time::Duration::minutes(minute));
}

fn store(f: &Fixture, n: u32, minute: i64, tel: &str) -> VersionId {
    at(f, minute);
    let (found, body) = vcon(n, tel);
    match f.store.create(&f.caller, &found, &body) {
        Ok(Created::New(version)) => version,
        other => panic!("vCon {n}: {other:?}"),
    }
}

fn person() -> Person {
    Person::from_json(&json!({"tel": [NUMBER]})).expect("a person")
}

fn bounds() -> Bounds {
    Bounds::new(1 << 20)
}

fn find(f: &Fixture, after: Option<Place>, bounds: &Bounds) -> Walked {
    f.store
        .person_find(&f.caller, &person(), after, bounds)
        .expect("a walk")
}

fn records(f: &Fixture, action: &str) -> Vec<Value> {
    f.store
        .records()
        .into_iter()
        .filter(|r| r["action"] == action)
        .collect()
}

#[test]
fn live_old_and_deleted_versions_are_found_and_say_which_they_are() {
    let f = fixture();
    let old = store(&f, 1, 1, NUMBER);
    at(&f, 2);
    let (found, body) = vcon(1, "+12025550142");
    f.store
        .replace(&f.caller, old, &found, &body)
        .expect("replaced");
    let deleted = store(&f, 2, 3, NUMBER);
    f.store
        .delete(
            &f.caller,
            uuid(2).parse().expect("uuid"),
            Retention::Years(7),
        )
        .expect("deleted");
    let live = store(&f, 3, 4, "(555) 555-0101");
    store(&f, 4, 5, "+12025550143");
    at(&f, 10);
    let walked = find(&f, None, &bounds());
    let seen: Vec<_> = walked
        .found
        .iter()
        .map(|h| {
            (
                h.version,
                h.standing,
                h.seen.sure(),
                h.seen.parties[0].erase,
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (old, Standing::Old, Some(Sure::Certain), None),
            (deleted, Standing::Deleted, Some(Sure::Certain), None),
            (live, Standing::Live, Some(Sure::Possible), Some("ready")),
        ],
        "in the order they were stored"
    );
    assert_eq!(
        (walked.looked_at, walked.next),
        (5, None),
        "all, and it is the end"
    );
}

#[test]
fn a_held_vcon_says_that_it_cannot_be_erased() {
    let f = fixture();
    store(&f, 1, 1, NUMBER);
    f.store
        .set_hold(&f.caller, uuid(1).parse().expect("uuid"), true)
        .expect("held");
    let walked = find(&f, None, &bounds());
    assert!(walked.found[0].held, "the hold");
    assert_eq!(
        walked.found[0].seen.parties[0].erase,
        Some("held"),
        "why not"
    );
}

#[test]
fn a_walk_in_small_steps_finds_what_one_call_finds() {
    let f = fixture();
    // Two of each time, so that the order within one time counts too.
    for n in 0..9 {
        store(
            &f,
            n,
            i64::from(n / 2),
            if n % 3 == 0 { NUMBER } else { "+12025550142" },
        );
    }
    at(&f, 60);
    let whole = find(&f, None, &bounds());
    assert_eq!(
        (whole.found.len(), whole.looked_at),
        (3, 9),
        "a third of nine"
    );
    for small in [
        Bounds {
            versions: 1,
            ..bounds()
        },
        Bounds {
            versions: 4,
            ..bounds()
        },
        Bounds {
            bytes: 1,
            ..bounds()
        },
        Bounds {
            hits: 1,
            ..bounds()
        },
        Bounds {
            time: Duration::ZERO,
            ..bounds()
        },
    ] {
        let (mut found, mut looked_at, mut after, mut calls) = (Vec::new(), 0, None, 0);
        loop {
            let part = find(&f, after, &small);
            found.extend(part.found);
            looked_at += part.looked_at;
            calls += 1;
            assert!(calls <= 10, "it ends: {small:?}");
            match part.next {
                Some(next) => after = Place::parse(&next.to_string()),
                None => break,
            }
        }
        assert_eq!(found, whole.found, "{small:?}");
        assert_eq!(looked_at, 9, "each once: {small:?}");
        assert!(calls > 1, "in steps: {small:?}");
    }
}

/// A vCon of three people: the caller is party 1.
fn of_three(f: &Fixture, n: u32, minute: i64) -> VersionId {
    at(f, minute);
    let body = serde_json::to_vec(&json!({
        "vcon": "0.4.0",
        "uuid": uuid(n),
        "created_at": "2026-10-23T12:00:00Z",
        "parties": [{"tel": "+12025550142"}, {"tel": NUMBER}, {"tel": "+12025550143"}],
    }))
    .expect("JSON");
    let found = inspect(&body, None, &Limits::new(1 << 20), &BTreeSet::new()).expect("a vCon");
    match f.store.create(&f.caller, &found, &body) {
        Ok(Created::New(version)) => version,
        other => panic!("vCon {n}: {other:?}"),
    }
}

/// Takes `party` out of vCon `n`.
fn erase(f: &Fixture, n: u32, version: VersionId, party: usize) -> VersionId {
    let request = Request {
        party,
        ..Request::default()
    };
    let uuid = uuid(n).parse().expect("uuid");
    f.store
        .erase_party(&f.caller, uuid, version, request, 1 << 20)
        .expect("erased")
        .version
}

fn versions(walked: &Walked) -> Vec<VersionId> {
    walked.found.iter().map(|found| found.version).collect()
}

/// An erasure puts its version at the time of the one it replaces, where
/// the walk has been. The other person in the vCon is found all the same.
#[test]
fn an_erasure_of_another_person_during_the_walk_hides_nobody() {
    let f = fixture();
    let first = of_three(&f, 1, 1);
    let second = of_three(&f, 2, 2);
    let bounds = bounds();
    // Inside one call, after the vCon was looked into.
    let mut walk = f.store.walk(&person(), None, &bounds).expect("a walk");
    assert_eq!(versions(&walk.walked), [first, second], "both");
    let erased = erase(&f, 1, first, 0);
    f.store
        .follow(&mut walk, &person(), &bounds)
        .expect("followed");
    assert_eq!(
        versions(&walk.walked),
        [second, erased],
        "what took its place"
    );
    assert!(walk.walked.left_out.is_empty(), "nothing is left out");

    // Between two calls: a vCon that the next one comes to.
    let one = Bounds {
        versions: 1,
        ..bounds
    };
    let part = find(&f, None, &one);
    assert_eq!(versions(&part), [erased], "the first call");
    let second = erase(&f, 2, second, 0);
    let part = find(&f, part.next, &one);
    assert_eq!(versions(&part), [second], "the next call");
}

#[test]
fn a_version_that_changes_twice_during_a_call_is_named() {
    let f = fixture();
    let first = of_three(&f, 1, 1);
    let mut walk = f.store.walk(&person(), None, &bounds()).expect("a walk");
    let second = erase(&f, 1, first, 0);
    f.store
        .follow(&mut walk, &person(), &bounds())
        .expect("followed");
    let third = erase(&f, 1, second, 2);
    let walked = f
        .store
        .settle_for_test(&f.caller, walk.walked)
        .expect("settled");
    assert!(walked.found.is_empty(), "what was found is gone");
    let named: Vec<_> = walked
        .left_out
        .iter()
        .map(|(why, _, v)| (*why, *v))
        .collect();
    assert_eq!(
        named,
        [(LeftOut::Changed, third)],
        "and what is there now is named"
    );
}

/// A replacement, a deletion and a purge between two calls.
#[test]
fn another_change_between_two_calls_hides_nobody() {
    let f = fixture();
    let first = store(&f, 1, 1, NUMBER);
    store(&f, 2, 2, NUMBER);
    let one = Bounds {
        versions: 1,
        ..bounds()
    };
    let part = find(&f, None, &one);
    at(&f, 3);
    let (_, body) = vcon(1, NUMBER);
    let body = String::from_utf8(body)
        .expect("text")
        .replace("12:00:00Z", "12:00:01Z")
        .into_bytes();
    let found = inspect(&body, None, &Limits::new(1 << 20), &BTreeSet::new()).expect("a vCon");
    let new = f
        .store
        .replace(&f.caller, first, &found, &body)
        .expect("replaced");
    f.store
        .delete(
            &f.caller,
            uuid(2).parse().expect("uuid"),
            Retention::Days(0),
        )
        .expect("purged");
    let (mut found, mut after) = (Vec::new(), part.next);
    while let Some(place) = after {
        let part = find(&f, Some(place), &one);
        found.extend(versions(&part));
        after = part.next;
    }
    assert_eq!(
        found,
        [new],
        "the new version, and nothing of the purged vCon"
    );
}

/// One party of a vCon is looked at for an erasure whatever the time, and
/// of the rest the answer says that it does not know.
#[test]
fn a_call_with_no_time_left_says_what_it_did_not_find_out() {
    let f = fixture();
    at(&f, 1);
    let body = serde_json::to_vec(&json!({
        "vcon": "0.4.0", "uuid": uuid(1), "created_at": "2026-10-23T12:00:00Z",
        "parties": [{"tel": NUMBER}, {"tel": NUMBER}],
    }))
    .expect("JSON");
    let found = inspect(&body, None, &Limits::new(1 << 20), &BTreeSet::new()).expect("a vCon");
    f.store.create(&f.caller, &found, &body).expect("stored");
    for (time, second) in [
        (Duration::from_secs(10), "ready"),
        (Duration::ZERO, "unknown"),
    ] {
        let walked = find(&f, None, &Bounds { time, ..bounds() });
        let erase: Vec<_> = walked.found[0]
            .seen
            .parties
            .iter()
            .map(|p| p.erase)
            .collect();
        assert_eq!(erase, [Some("ready"), Some(second)], "{time:?}");
    }
}

/// Numbers that are nearly the one asked for, and 2,000 vCons.
#[test]
fn of_many_vcons_only_those_of_the_person_are_found() {
    let f = fixture();
    let near = [
        "+15555550102",
        "+12125550101",
        concat!("+1555", "5551010"),
        "555-0102",
        "anonymous",
    ];
    let mut wanted = Vec::new();
    for n in 0..2_000 {
        let hit = n % 100 == 7;
        let tel = if hit {
            NUMBER
        } else {
            near[n as usize % near.len()]
        };
        let version = store(&f, n, i64::from(n), tel);
        if hit {
            wanted.push(version);
        }
    }
    let (mut found, mut after, mut looked_at) = (Vec::new(), None, 0);
    loop {
        let part = find(
            &f,
            after,
            &Bounds {
                versions: 300,
                ..bounds()
            },
        );
        found.extend(versions(&part));
        looked_at += part.looked_at;
        after = part.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(
        (found, looked_at),
        (wanted, 2_000),
        "each of them, and no other"
    );
}

#[test]
fn what_cannot_be_looked_into_is_named() {
    let f = fixture();
    let large = store(&f, 1, 1, NUMBER);
    let damaged = store(&f, 2, 2, NUMBER);
    let object = f.store.object_file(damaged);
    f.fs.remove(&object).expect("removed");
    f.fs.write_new(&object, b"not a sealed body")
        .expect("damaged");
    let small = Bounds {
        inflated: 10,
        ..bounds()
    };
    let walked = find(&f, None, &small);
    let named: Vec<_> = walked
        .left_out
        .iter()
        .map(|(why, _, v)| (*why, *v))
        .collect();
    assert_eq!(
        named,
        [(LeftOut::TooLarge, large), (LeftOut::Damaged, damaged)],
        "each with why"
    );
    assert!(walked.found.is_empty(), "and nothing is claimed of them");
}

#[test]
fn the_mark_of_a_person_is_of_that_person_and_tenant() {
    let (f, other) = (fixture(), fixture());
    let same = Person::from_json(&json!({"tel": ["001 555 555 0101"]})).expect("a person");
    let another = Person::from_json(&json!({"tel": ["+15555550102"]})).expect("a person");
    let mark = |f: &Fixture, person: &Person| f.store.person_mark(person).expect("a mark");
    assert_eq!(mark(&f, &person()), mark(&f, &same), "in another writing");
    assert_ne!(mark(&f, &person()), mark(&f, &another), "another person");
    assert_ne!(
        mark(&f, &person()),
        mark(&other, &person()),
        "another tenant"
    );
}

#[test]
fn the_log_holds_a_fingerprint_and_numbers_and_nobody() {
    let f = fixture();
    let version = store(&f, 1, 1, NUMBER);
    store(&f, 2, 2, "555-0101");
    find(&f, None, &bounds());
    find(&f, None, &bounds());
    let calls = records(&f, "person_find");
    assert_eq!(calls.len(), 2, "one for each call");
    assert_eq!(
        calls[0]["target"], "certain=1 possible=1 mentioned=0 looked_at=2 left_out=0 more=false",
        "what it found"
    );
    let print = calls[0]["fingerprint"].as_str().expect("a fingerprint");
    assert_eq!(
        print, calls[1]["fingerprint"],
        "the same person, the same one"
    );
    let hits = records(&f, "person_find_hit");
    assert_eq!(hits.len(), 4, "two for each call");
    assert_eq!(
        (&hits[0]["target"], &hits[0]["version"]),
        (&json!(uuid(1)), &json!(version.to_string())),
        "the version found"
    );
    let log = serde_json::to_string(&f.store.records()).expect("JSON");
    assert!(
        !log.contains("5550101") && !log.contains("555-0101"),
        "no number"
    );
    let mark = f.store.person_mark(&person()).expect("a mark");
    assert!(!log.contains(&mark), "the mark of a run is not in the log");
}
