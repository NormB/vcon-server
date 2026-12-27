// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The IETF core draft's own examples, kept byte for byte in
//! tests/fixtures/ietf, must read as the form and uuid the draft gives them:
//! those of core-04, and the unsigned, the signed and the encrypted one of
//! core-05.

use std::collections::BTreeSet;

use uuid::Uuid;

use crate::Form;
use crate::form::form_of;
use crate::identity::encrypted_identity;
use crate::jose::check_encrypted;
use crate::json::{Budget, parse_object};
use crate::read::Limits;
use crate::rules::{Allow, Version, accept, check, check_allowing};

/// What a reader allows of the examples of core-04, which have no `vcon`
/// member.
fn unversioned() -> Allow {
    Allow::default().with_unversioned(true)
}
use crate::signed::signed_identity;

const UNSIGNED: &[u8] = include_bytes!("../tests/fixtures/ietf/ab_call_ext_rec.vcon");
const SIGNED: &[u8] = include_bytes!("../tests/fixtures/ietf/ab_call_ext_rec_signed.vcon");
const ENCRYPTED: &[u8] = include_bytes!("../tests/fixtures/ietf/ab_call_ext_rec_encrypted.vcon");

const UNSIGNED_05: &[u8] = include_bytes!("../tests/fixtures/ietf/core-05/ab_call_ext_rec.vcon");
const SIGNED_05: &[u8] =
    include_bytes!("../tests/fixtures/ietf/core-05/ab_call_ext_rec_signed.vcon");
const ENCRYPTED_05: &[u8] =
    include_bytes!("../tests/fixtures/ietf/core-05/ab_call_ext_rec_encrypted.vcon");

/// The uuid all three examples share (core-04, Appendix A.4 to A.7).
const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

/// The uuid the core-05 examples share (Appendix B.4, B.6 and B.7).
const ID_05: &str = "01a16b86-96e7-80a8-b9a2-279e0d16bc46";

fn id() -> Uuid {
    ID.parse().expect("the draft's uuid")
}

fn id_05() -> Uuid {
    ID_05.parse().expect("the draft's uuid")
}

#[test]
fn the_unsigned_example_of_core_05_reads_as_unsigned() {
    let object = parse_object(UNSIGNED_05).expect("B.4 is one JSON object");
    assert_eq!(
        form_of(&object),
        Ok(Form::Unsigned),
        "B.4 has neither the JWS nor the JWE members"
    );
    assert_eq!(
        check(&object, &BTreeSet::new()),
        Ok(Version::V0_5_0),
        "B.4 keeps every rule of the draft it is an example of"
    );
    assert_eq!(
        accept(&object, &BTreeSet::new(), Allow::default()).map(|(uuid, _)| uuid),
        Ok(id_05()),
        "B.4 carries the uuid the core-05 examples share, and needs no extension"
    );
}

#[test]
fn the_unsigned_example_reads_as_unsigned() {
    let object = parse_object(UNSIGNED).expect("A.4 is one JSON object");
    assert_eq!(
        form_of(&object),
        Ok(Form::Unsigned),
        "A.4 has neither the JWS nor the JWE members"
    );
    assert_eq!(
        check_allowing(&object, &BTreeSet::new(), unversioned()).map(|taken| taken.version),
        Ok(Version::V0_4_0),
        "A.4 keeps every rule of the draft it is an example of"
    );
    assert_eq!(
        accept(&object, &BTreeSet::new(), unversioned()).map(|(uuid, _)| uuid),
        Ok(id()),
        "A.4 carries the uuid all three examples share, and needs no extension"
    );
}

#[test]
fn the_signed_example_reads_as_signed() {
    let object = parse_object(SIGNED).expect("A.6 is one JSON object");
    assert_eq!(
        form_of(&object),
        Ok(Form::Signed),
        "A.6 has a JWS's payload and signatures"
    );
    let mut budget = Budget::of(&Limits::new(1 << 20));
    assert_eq!(
        signed_identity(&object, &mut budget, &BTreeSet::new(), unversioned())
            .map(|(uuid, ..)| uuid),
        Ok(id()),
        "A.6's payload is A.4, so it has A.4's uuid; it does not say its version, and its \
         alg and x5c are in both headers with one value, as a 0.4.0 vCon may have them"
    );
}

#[test]
fn the_signed_example_of_core_05_reads_as_signed() {
    let object = parse_object(SIGNED_05).expect("B.6 is one JSON object");
    assert_eq!(
        form_of(&object),
        Ok(Form::Signed),
        "B.6 has a JWS's payload and signatures"
    );
    let mut budget = Budget::of(&Limits::new(1 << 20));
    assert_eq!(
        signed_identity(&object, &mut budget, &BTreeSet::new(), Allow::default())
            .map(|(uuid, ..)| uuid),
        Ok(id_05()),
        "B.6's payload is B.4, a 0.5.0 vCon: alg is protected and x5c is in header"
    );
}

#[test]
fn the_encrypted_example_reads_as_encrypted() {
    let object = parse_object(ENCRYPTED).expect("A.7 is one JSON object");
    assert_eq!(
        form_of(&object),
        Ok(Form::Encrypted),
        "A.7 has a JWE's ciphertext and recipients"
    );
    assert_eq!(
        check_encrypted(&object),
        Err(crate::read::Rejection::RepeatedHeaderParameter),
        "A.7 has enc in three headers, which core-05 6.3 forbids"
    );
    assert_eq!(
        encrypted_identity(&object),
        Ok(id()),
        "A.7's unprotected header carries the uuid the three examples share"
    );
}

#[test]
fn the_encrypted_example_of_core_05_reads_as_encrypted() {
    let object = parse_object(ENCRYPTED_05).expect("B.7 is one JSON object");
    assert_eq!(
        form_of(&object),
        Ok(Form::Encrypted),
        "B.7 has a JWE's ciphertext and recipients"
    );
    assert_eq!(
        check_encrypted(&object),
        Ok(()),
        "B.7 has alg and enc in the protected header, and a recipient with its key only"
    );
    assert_eq!(
        encrypted_identity(&object),
        Ok(id_05()),
        "B.7's unprotected header carries the uuid the core-05 examples share"
    );
}
