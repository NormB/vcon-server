// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Any JSON text as the `unprotected` member of an encrypted vCon: the
//! header the uuid is read from, checked against the protected header for
//! a repeated parameter.
#![no_main]

use libfuzzer_sys::fuzz_target;
use vcon::Form;
use vcon_fuzz::{LIMITS, jwe, supported};

fuzz_target!(|unprotected: &[u8]| {
    let found = vcon::read::inspect(&jwe(unprotected), None, &LIMITS, &supported());
    if let Ok(found) = found {
        assert_eq!(
            found.form,
            Form::Encrypted,
            "a body built as a JWE reads as nothing else"
        );
    }
});
