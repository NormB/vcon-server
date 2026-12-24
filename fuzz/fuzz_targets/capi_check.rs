// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Any body, checked through libvcon's C interface: the verdict is the
//! reader's, with its rule and place, and what the library allocated is
//! given back. The first byte chooses the options.
#![no_main]

use std::ffi::{CStr, c_char};
use std::ptr;

use libfuzzer_sys::fuzz_target;
use vcon::read::Rejection;
use vcon_capi::{
    VCON_INVALID, VCON_OK, vcon_buf, vcon_check, vcon_check_opts, vcon_error, vcon_free, vcon_str,
};
use vcon_fuzz::{LIMITS, SUPPORTED, supported};

const GZIP: &str = "application/vcon+gzip";

fn given(text: &str) -> vcon_str {
    vcon_str {
        s: text.as_ptr().cast(),
        len: text.len(),
    }
}

fn text(chars: &[c_char]) -> &str {
    // SAFETY: vcon_check ends each text of the error it fills with a NUL.
    let text = unsafe { CStr::from_ptr(chars.as_ptr()) };
    text.to_str().expect("UTF-8")
}

fuzz_target!(|input: &[u8]| {
    let Some((&choice, body)) = input.split_first() else {
        return;
    };
    let typed = choice & 4 != 0;
    let allow = vcon::rules::Allow::default()
        .with_unversioned(choice & 1 != 0)
        .with_unlisted_members(choice & 2 != 0);
    let wanted =
        vcon::read::inspect_allowing(body, typed.then_some(GZIP), &LIMITS, &supported(), allow);

    let extension = given(SUPPORTED);
    let opts = vcon_check_opts {
        size: size_of::<vcon_check_opts>(),
        allow: u32::from(choice & 3),
        max_inflated: LIMITS.inflated,
        content_type: given(if typed { GZIP } else { "" }),
        supported: &raw const extension,
        n_supported: 1,
    };
    let mut warnings = vcon_buf {
        data: ptr::null_mut(),
        len: 0,
    };
    let mut error = vcon_error {
        size: size_of::<vcon_error>(),
        cut: 0,
        kind: [0; 32],
        rule: [0; 48],
        at: [0; 128],
        text: [0; 256],
    };
    // SAFETY: each pointer is to a value of this function, with its length.
    let result = unsafe {
        vcon_check(
            &raw const opts,
            body.as_ptr().cast(),
            body.len(),
            &raw mut warnings,
            &raw mut error,
        )
    };
    match wanted {
        Ok(found) => {
            assert_eq!(result, VCON_OK, "taken, as by the reader");
            // SAFETY: VCON_OK gave this pointer and length.
            let list = unsafe { std::slice::from_raw_parts(warnings.data.cast(), warnings.len) };
            let list: Vec<serde_json::Value> = serde_json::from_slice(list).expect("an array");
            assert_eq!(list.len(), found.warnings.len(), "each warning once");
        }
        Err(rejection) => {
            assert_eq!(result, VCON_INVALID, "refused, as by the reader");
            assert_eq!(text(&error.kind), rejection.slug(), "in its word");
            if let Rejection::Rule(broken) = rejection {
                assert_eq!(text(&error.rule), broken.rule, "by its rule");
                assert_eq!(text(&error.at), broken.at.to_string(), "at its place");
            }
        }
    }
    // SAFETY: the library's own buffer, or an empty one.
    unsafe { vcon_free(&raw mut warnings) };
});
