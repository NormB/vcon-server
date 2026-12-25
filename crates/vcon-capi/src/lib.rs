// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `libvcon`: the C interface of the `vcon` crate. It checks a vCon by the
//! rules and in the words of vcon-server, and builds one from a finished
//! call. It is made for programs in C, such as a SIP proxy that forks.
//!
//! This file is the interface: `assets/vcon.h` is generated from it, its
//! comments included, so they are written for a reader of C. The pointers are
//! read and written in `border`; `check` and `call` hold no unsafe code.
//!
//! No state is kept: nothing is started, locked or opened, and no call knows
//! of another. See the README for what that gives a program that forks.

#![expect(
    clippy::missing_safety_doc,
    reason = "the comments are those of the C header, which say what each pointer must be"
)]
#![expect(
    clippy::exhaustive_structs,
    reason = "a C structure is what its header says; `size` is how one grows"
)]

use std::ffi::{c_char, c_int, c_void};

mod border;
#[forbid(unsafe_code)]
mod call;
#[forbid(unsafe_code)]
mod check;
#[cfg(vcon_capi_panic)]
mod planted;
#[cfg(test)]
mod tests;

/// Done.
pub const VCON_OK: c_int = 0;
/// vcon_check: not a vCon that the rules take.
pub const VCON_INVALID: c_int = 1;
/// vcon_build: a value of the call is wrong; the error says which.
pub const VCON_BAD_CALL: c_int = 2;
/// The function was called wrongly: a NULL, a wrong `size`, an unknown flag,
/// or text that is not UTF-8.
pub const VCON_USAGE: c_int = 3;
/// A bug in the library, caught before it reached the caller. A later version
/// may add a result: take an unknown one as a failure.
pub const VCON_INTERNAL: c_int = 4;

/// For `allow`: take a vCon with no `vcon` member (rule 4.1.1-present).
pub const VCON_ALLOW_UNVERSIONED: u32 = 1;
/// For `allow`: take a member that no draft defines and that `extensions`
/// does not account for (rules 4.1.3-members and 2.5-member-name).
pub const VCON_ALLOW_UNLISTED_MEMBERS: u32 = 2;

/// Text or bytes with a length; no NUL is needed. A length of 0 is "not
/// given", whatever the pointer. Text is UTF-8. The library reads it during
/// the call only, and keeps no pointer to it.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
#[allow(non_camel_case_types, reason = "the name of the C type")]
pub struct vcon_str {
    /// The first byte.
    pub s: *const c_char,
    /// How many bytes.
    pub len: usize,
}

/// Bytes the library allocated in the heap of this process, with no NUL at
/// the end. Give them back with vcon_free, never with free(), and in the
/// process that got them: the pointer must not go into shared memory. Do not
/// change data or len: vcon_free needs both as they were given. To send the
/// bytes in parts, keep an offset of your own. A function that is given one
/// overwrites it and does not free what it held.
#[repr(C)]
#[derive(Debug)]
#[allow(non_camel_case_types, reason = "the name of the C type")]
pub struct vcon_buf {
    /// The first byte, or NULL.
    pub data: *mut c_char,
    /// How many bytes.
    pub len: usize,
}

/// Why a call failed, in the caller's own memory. Set `size` before the call.
/// It is filled on every result but VCON_OK, unless its `size` is wrong. Each
/// text ends with a NUL. It repeats nothing of a vCon that was checked, so it
/// is safe to log.
#[repr(C)]
#[derive(Debug)]
#[allow(non_camel_case_types, reason = "the name of the C type")]
pub struct vcon_error {
    /// sizeof(vcon_error)
    pub size: usize,
    /// 1 when a text was too long and is cut, at a whole character.
    pub cut: c_int,
    /// The word vcon-server uses, such as "bad-event"; "usage" and "internal"
    /// for those two results.
    pub kind: [c_char; 32],
    /// The rule that is broken, such as "4.3.4-party", or "".
    pub rule: [c_char; 48],
    /// Where, as a JSON pointer such as "/events/0/party", or "".
    pub at: [c_char; 128],
    /// One sentence for a log.
    pub text: [c_char; 256],
}

/// How vcon_check judges. Zero it, set `size`, then what you need.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
#[allow(non_camel_case_types, reason = "the name of the C type")]
pub struct vcon_check_opts {
    /// sizeof(vcon_check_opts)
    pub size: usize,
    /// VCON_ALLOW_* flags; one that is unknown is VCON_USAGE.
    pub allow: u32,
    /// The most bytes that inflating a gzipped body may give; 0 is 64 MiB.
    pub max_inflated: u64,
    /// The media type the body came with; optional.
    pub content_type: vcon_str,
    /// The extensions you support in "critical"; NULL when there are none.
    pub supported: *const vcon_str,
    /// How many there are.
    pub n_supported: usize,
}

/// One party of a call, written as given: to mask an address, mask it before
/// you give it. At least one of the three is needed.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
#[allow(non_camel_case_types, reason = "the name of the C type")]
pub struct vcon_party {
    /// A SIP URI.
    pub sip: vcon_str,
    /// A telephone number, best as a tel: URI.
    pub tel: vcon_str,
    /// A name for a person to read.
    pub name: vcon_str,
}

/// A finished call. Zero it, set `size`, then what you have.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
#[allow(non_camel_case_types, reason = "the name of the C type")]
pub struct vcon_call {
    /// sizeof(vcon_call)
    pub size: usize,
    /// Required; vcon_make_uuid makes one.
    pub uuid: vcon_str,
    /// When the vCon is made, in milliseconds since 1970, UTC. Required.
    pub created_ms: i64,
    /// When the call started, in the same unit. Required. It is the start of
    /// the session and of its dialog.
    pub start_ms: i64,
    /// From the answer to the end, in milliseconds; -1 when the call was not
    /// answered.
    pub duration_ms: i64,
    /// One or more; the first is the caller.
    pub parties: *const vcon_party,
    /// How many there are.
    pub n_parties: usize,
    /// Optional.
    pub subject: vcon_str,
    /// Required when the call was not answered, and refused when it was:
    /// "no-answer", "congestion", "failed", "busy", "hung-up" or
    /// "voicemail-no-message".
    pub disposition: vcon_str,
    /// Optional: where the recording of an answered call is; https.
    pub recording_url: vcon_str,
    /// Its media type, such as "audio/x-wav"; optional.
    pub recording_type: vcon_str,
    /// The SHA-512 of the recording: 64 raw bytes. Required with the URL.
    pub recording_sha512: vcon_str,
    /// 1 writes the vCon gzipped.
    pub gzip: c_int,
}

/// Checks `len` bytes at `body`: a vCon that is unsigned, signed or encrypted,
/// gzipped or not. No signature is verified and nothing is decrypted.
///
/// `opts` may be NULL. `warnings` may be NULL; else VCON_OK puts a JSON array
/// there, to be freed with vcon_free: an object with "rule", "kind", "at" and
/// "text" for each advice of the draft that the vCon does not follow. `error`
/// may be NULL. Every other result leaves `warnings` {NULL, 0}.
///
/// Returns VCON_OK, VCON_INVALID, VCON_USAGE or VCON_INTERNAL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcon_check(
    opts: *const vcon_check_opts,
    body: *const c_void,
    len: usize,
    warnings: *mut vcon_buf,
    error: *mut vcon_error,
) -> c_int {
    let work = || {
        // SAFETY: the caller's pointers are what the header asks.
        let rules = unsafe { border::rules(opts) }?;
        if body.is_null() {
            return Err(border::usage("body is NULL"));
        }
        // SAFETY: as above.
        let body = unsafe { border::array(body.cast::<u8>(), len, "body") }?;
        check::check(body, &rules, !warnings.is_null())
    };
    // SAFETY: as above.
    unsafe { border::answer(warnings, error, work) }
}

/// Builds the vCon of a finished call, in the 0.5.0 syntax, and puts it in
/// `out`, to be freed with vcon_free. `error` may be NULL. Every result but
/// VCON_OK leaves `out` {NULL, 0}.
///
/// Returns VCON_OK, VCON_BAD_CALL, VCON_USAGE or VCON_INTERNAL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcon_build(
    call: *const vcon_call,
    out: *mut vcon_buf,
    error: *mut vcon_error,
) -> c_int {
    let work = || {
        if out.is_null() {
            return Err(border::usage("out is NULL"));
        }
        // SAFETY: the caller's pointers are what the header asks.
        let call = unsafe { border::call(call) }?;
        call::build(&call).map(Some)
    };
    // SAFETY: as above.
    unsafe { border::answer(out, error, work) }
}

/// Makes a version 8 uuid as section 4.1.2 of the vCon draft recommends: the
/// time, 12 bits of the caller's, and a hash of the host's name. Writes 36
/// characters and a NUL to `out`.
///
/// Only the low 12 bits of `seq` count. Two calls with the same `unix_ms`,
/// `seq` and `host` give the same uuid, so workers that share a host's name
/// must share one counter of time and sequence, and two instances on one
/// machine need a `host` each.
///
/// Returns VCON_OK, VCON_USAGE (a NULL, an empty `host`, or a time that does
/// not fit 48 bits; `out` is then "") or VCON_INTERNAL.
///
/// cbindgen:ptrs-as-arrays=[[out;37]]
#[allow(
    rustdoc::broken_intra_doc_links,
    reason = "the line above is for cbindgen and is no link"
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcon_make_uuid(
    unix_ms: u64,
    seq: u16,
    host: vcon_str,
    out: *mut c_char,
) -> c_int {
    // SAFETY: the caller's pointers are what the header asks.
    unsafe { border::make_uuid(unix_ms, seq, host, out) }
}

/// Frees what vcon_check or vcon_build gave, and sets `buf` to {NULL, 0}, so
/// that a second call does nothing. NULL and {NULL, 0} are fine.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcon_free(buf: *mut vcon_buf) {
    // SAFETY: the caller's pointer is what the header asks.
    unsafe { border::free(buf) }
}

/// The version of the library in use, such as "0.1.0": static, never freed.
#[unsafe(no_mangle)]
pub extern "C" fn vcon_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast()
}
