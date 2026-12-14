// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Kani proofs of two decisions the reader makes on a parsed body: which
//! form it is in ([`form_by`], all of `form_of` but its lookup) and whether
//! it requires an extension the caller does not support
//! ([`refuse_unsupported`], the end of `check_critical`). Compiled only by
//! `cargo kani` (scripts/kani.sh); the development page says what each
//! proves, its bound, and what none of them covers.
//!
//! What is not in them, because Kani did not finish on it: any read of a
//! `serde_json` value. Looking a member up in an object is a search of the
//! standard library's B-tree (ten minutes without an answer for an object
//! of nine members), and reading `critical` as an array of strings did not
//! end in four minutes for one name. So each proof starts where those reads
//! end: at which members are present, and at the names the two members
//! list. Nor are the bytes of a body, gzip or the JSON parser in them; the
//! fuzz targets read those.

use crate::Form;
use crate::critical::refuse_unsupported;
use crate::form::form_by;
use crate::read::Rejection;

/// For every one of the 1,024 combinations of the ten marker members,
/// present or absent: the body is told to be exactly one form or is
/// refused. A signed pair whole, an encrypted pair whole and any of the
/// six arrays of an unsigned vCon each mark a form: exactly one marked is
/// that form, more than one is refused as ambiguous and never read as any
/// of them, and none is no form. The decision asks for no other name, so
/// no other member, `uuid` among them, can change it.
#[kani::proof]
#[kani::unwind(12)]
fn every_combination_of_markers_is_one_form_or_refused() {
    // The signed pair, the encrypted pair, and the six members that mark
    // an unsigned vCon.
    let [payload, signatures, ciphertext, recipients]: [bool; 4] = kani::any();
    let unsigned_markers: [bool; 6] = kani::any();
    let [parties, dialog, analysis, attachments, sessions, events] = unsigned_markers;
    let has = |name: &str| match name {
        "payload" => payload,
        "signatures" => signatures,
        "ciphertext" => ciphertext,
        "recipients" => recipients,
        "parties" => parties,
        "dialog" => dialog,
        "analysis" => analysis,
        "attachments" => attachments,
        "sessions" => sessions,
        "events" => events,
        _ => panic!("the decision asks only for the ten marker members"),
    };

    let found = form_by(has);

    let signed = payload && signatures;
    let encrypted = ciphertext && recipients;
    let unsigned = parties || dialog || analysis || attachments || sessions || events;
    let forms = u8::from(signed) + u8::from(encrypted) + u8::from(unsigned);
    if forms > 1 {
        assert!(
            found == Err(Rejection::AmbiguousForm),
            "the members of two forms: refused, never read as any form"
        );
    } else if signed {
        assert!(found == Ok(Form::Signed), "the signed pair alone: signed");
    } else if encrypted {
        assert!(
            found == Ok(Form::Encrypted),
            "the encrypted pair alone: encrypted"
        );
    } else if unsigned {
        assert!(
            found == Ok(Form::Unsigned),
            "no pair, an unsigned marker: unsigned"
        );
    } else {
        assert!(
            found == Err(Rejection::NoForm),
            "no pair, no marker: no form"
        );
    }
}

/// The extension names the proof draws from.
const NAMES: [&str; 3] = ["a", "b", "c"];

/// The most names a vCon requires in the proof: each of the three once, or
/// one twice and another.
const REQUIRED: usize = 3;

/// Which of [`NAMES`] a name is.
fn index_of(name: &str) -> usize {
    match name.as_bytes() {
        [b'a'] => 0,
        [b'b'] => 1,
        [b'c'] => 2,
        _ => panic!("only the names drawn are asked about"),
    }
}

/// A vCon that requires an unsupported extension is always refused. For
/// every list of up to [`REQUIRED`] required names, each any of three, and
/// every set of supported names among the three: the check passes only
/// when every name required is supported, and otherwise refuses by name,
/// naming each unsupported name and no other.
#[kani::proof]
#[kani::unwind(5)]
fn an_unsupported_critical_extension_is_always_refused() {
    let len: usize = kani::any();
    kani::assume(len <= REQUIRED);
    let picks: [usize; REQUIRED] = kani::any();
    let mut storage = [""; REQUIRED];
    let mut requires = [false; NAMES.len()];
    for at in 0..len {
        kani::assume(picks[at] < NAMES.len());
        requires[picks[at]] = true;
        // Not `NAMES[picks[at]]`: each arm's length is then a constant to
        // Kani, and the copy the refusal makes of a name is of a known size.
        storage[at] = match picks[at] {
            0 => "a",
            1 => "b",
            _ => "c",
        };
    }
    let supports: [bool; NAMES.len()] = kani::any();

    let checked = refuse_unsupported(&storage[..len], |name| supports[index_of(name)]);

    let mut unsupported = [false; NAMES.len()];
    let mut any_unsupported = false;
    for index in 0..NAMES.len() {
        unsupported[index] = requires[index] && !supports[index];
        any_unsupported |= unsupported[index];
    }
    match checked {
        Ok(()) => assert!(!any_unsupported, "passed, so every name is supported"),
        Err(Rejection::UnsupportedCritical(names)) => {
            assert!(any_unsupported, "refused only when a name is unsupported");
            for index in 0..NAMES.len() {
                let mut named = false;
                for name in &names {
                    named |= index_of(name) == index;
                }
                assert!(
                    named == unsupported[index],
                    "the refusal names each unsupported name and no other"
                );
            }
        }
        Err(_) => panic!("required names get no other refusal"),
    }
}
