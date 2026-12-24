// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The border with C: every pointer of a caller is read and written here,
//! and no panic goes past it.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ffi::{c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::{ptr, slice};

use vcon::rules::Allow;

use crate::call::{Call, Party};
use crate::check::Rules;
use crate::{
    VCON_ALLOW_UNLISTED_MEMBERS, VCON_ALLOW_UNVERSIONED, VCON_INTERNAL, VCON_OK, VCON_USAGE,
    vcon_buf, vcon_call, vcon_check_opts, vcon_error, vcon_party, vcon_str,
};

/// What inflating may give when the caller sets no limit.
const DEFAULT_INFLATED: u64 = 64 << 20;

/// The longest slice Rust can hold: a longer one is no real length.
const MAX_LEN: usize = isize::MAX as usize;

/// Why a call failed: its result, and the texts of a [`vcon_error`].
#[derive(Debug, PartialEq)]
pub(crate) struct Failure {
    pub(crate) result: c_int,
    pub(crate) kind: &'static str,
    pub(crate) rule: &'static str,
    pub(crate) at: String,
    pub(crate) text: Cow<'static, str>,
}

/// The function was called wrongly, as `text` says.
pub(crate) fn usage(text: impl Into<Cow<'static, str>>) -> Failure {
    Failure {
        result: VCON_USAGE,
        kind: "usage",
        rule: "",
        at: String::new(),
        text: text.into(),
    }
}

/// A bug of the library.
pub(crate) fn internal(text: impl Into<Cow<'static, str>>) -> Failure {
    Failure {
        result: VCON_INTERNAL,
        kind: "internal",
        rule: "",
        at: String::new(),
        text: text.into(),
    }
}

/// Runs `work` and turns a panic into a [`Failure`]. Nothing `work` borrows
/// is used after a panic, so no broken state is seen.
fn caught<T>(work: impl FnOnce() -> Result<T, Failure>) -> Result<T, Failure> {
    let guarded = AssertUnwindSafe(|| {
        #[cfg(vcon_capi_panic)]
        crate::planted::trip();
        work()
    });
    catch_unwind(guarded).unwrap_or_else(|_| {
        Err(internal(
            "the library panicked; the reason is on standard error",
        ))
    })
}

/// Runs `work`, puts the bytes it gives in `out` and the reason of a failure
/// in `error`, and answers with the result. `out` is {NULL, 0} unless `work`
/// gave bytes.
///
/// # Safety
///
/// `out` and `error` are each NULL or point to one of its type that may be
/// written, `error` with its `size` set.
pub(crate) unsafe fn answer(
    out: *mut vcon_buf,
    error: *mut vcon_error,
    work: impl FnOnce() -> Result<Option<Vec<u8>>, Failure>,
) -> c_int {
    if !out.is_null() {
        // SAFETY: not NULL, so the caller's own to write.
        unsafe { out.write(NOTHING) };
    }
    if !error.is_null() {
        // SAFETY: not NULL, and the size comes first; the rest may not be set
        // yet, and is not read.
        let size = unsafe { error.cast::<usize>().read() };
        if size != size_of::<vcon_error>() {
            return VCON_USAGE;
        }
    }
    let failure = match caught(work) {
        Ok(bytes) => {
            if let Some(bytes) = bytes
                && !out.is_null()
            {
                // SAFETY: not NULL, so the caller's own to write.
                unsafe { out.write(handed_over(bytes)) };
            }
            return VCON_OK;
        }
        Err(failure) => failure,
    };
    if !error.is_null() {
        // SAFETY: not NULL and of the size of this type.
        unsafe { error.write(written(&failure)) };
    }
    failure.result
}

const NOTHING: vcon_buf = vcon_buf {
    data: ptr::null_mut(),
    len: 0,
};

/// `bytes` as the caller's own, until [`free`].
fn handed_over(bytes: Vec<u8>) -> vcon_buf {
    let len = bytes.len();
    let data = Box::into_raw(bytes.into_boxed_slice());
    vcon_buf {
        data: data.cast(),
        len,
    }
}

/// # Safety
///
/// `buf` is NULL or points to a buffer that is {NULL, 0} or from
/// [`handed_over`], unchanged and not yet freed.
pub(crate) unsafe fn free(buf: *mut vcon_buf) {
    if buf.is_null() {
        return;
    }
    // SAFETY: not NULL, so one of its type, which the caller lets us write.
    let vcon_buf { data, len } = unsafe { buf.replace(NOTHING) };
    if data.is_null() {
        return;
    }
    let bytes = ptr::slice_from_raw_parts_mut(data.cast::<u8>(), len);
    // SAFETY: handed_over took this pointer and length from a Box.
    drop(unsafe { Box::from_raw(bytes) });
}

fn written(failure: &Failure) -> vcon_error {
    let mut cut = false;
    let kind = fixed(failure.kind, &mut cut);
    let rule = fixed(failure.rule, &mut cut);
    let at = fixed(&failure.at, &mut cut);
    let text = fixed(&failure.text, &mut cut);
    vcon_error {
        size: size_of::<vcon_error>(),
        cut: cut.into(),
        kind,
        rule,
        at,
        text,
    }
}

/// `text` in `N` bytes with a NUL at its end. A text that is too long is cut
/// after its last whole character that fits, and `cut` is set.
fn fixed<const N: usize>(text: &str, cut: &mut bool) -> [c_char; N] {
    let fits = &text[..text.floor_char_boundary(N - 1)];
    *cut |= fits.len() < text.len();
    let mut out = [0; N];
    for (to, from) in out.iter_mut().zip(fits.bytes()) {
        *to = c_char::from_ne_bytes([from]);
    }
    out
}

/// The bytes of `given`, or `None` when it has none.
///
/// # Safety
///
/// `given.s` points to `given.len` bytes that nothing writes during `'a`.
unsafe fn bytes<'a>(given: vcon_str, name: &str) -> Result<Option<&'a [u8]>, Failure> {
    if given.len == 0 {
        return Ok(None);
    }
    // SAFETY: the caller's promise.
    unsafe { array(given.s.cast::<u8>(), given.len, name) }.map(Some)
}

/// The text of `given`, or `None` when it has none.
///
/// # Safety
///
/// As [`bytes`].
unsafe fn text<'a>(given: vcon_str, name: &str) -> Result<Option<&'a str>, Failure> {
    // SAFETY: the caller's promise.
    let Some(bytes) = unsafe { bytes(given, name) }? else {
        return Ok(None);
    };
    std::str::from_utf8(bytes)
        .map(Some)
        .map_err(|_| usage(format!("{name} is not UTF-8")))
}

/// The `len` elements at `first`, one or more.
///
/// # Safety
///
/// `first` is NULL or points to `len` elements that nothing writes during
/// `'a`.
unsafe fn array<'a, T>(first: *const T, len: usize, name: &str) -> Result<&'a [T], Failure> {
    if first.is_null() {
        return Err(usage(format!("{name} is NULL and its length is not 0")));
    }
    if len > MAX_LEN / size_of::<T>() {
        return Err(usage(format!("the length of {name} is not a real one")));
    }
    // SAFETY: not NULL, no longer than a slice can be, and the caller's
    // promise for the rest.
    Ok(unsafe { slice::from_raw_parts(first, len) })
}

/// # Safety
///
/// `body` is NULL or points to `len` bytes that nothing writes during `'a`.
pub(crate) unsafe fn body<'a>(body: *const c_void, len: usize) -> Result<&'a [u8], Failure> {
    if body.is_null() {
        return Err(usage("body is NULL"));
    }
    // SAFETY: the caller's promise.
    unsafe { array(body.cast::<u8>(), len, "body") }
}

/// Reads a structure whose first member is its size. Only the size of this
/// version is taken: a larger one is of a newer header, and there is no older
/// one yet. The version that adds a member at the end takes the sizes before
/// it as well, and reads the new member as not given.
///
/// # Safety
///
/// `given` is NULL or points to a `T` whose first member is its size, a
/// `size_t`, and of which as many bytes may be read as that size says.
unsafe fn sized<T: Copy>(given: *const T, name: &str) -> Result<T, Failure> {
    if given.is_null() {
        return Err(usage(format!("{name} is NULL")));
    }
    // SAFETY: not NULL, and the size comes first.
    let size = unsafe { given.cast::<usize>().read() };
    if size != size_of::<T>() {
        return Err(usage(format!(
            "the size of {name} is {size}, not {} as in version {} of the library",
            size_of::<T>(),
            env!("CARGO_PKG_VERSION")
        )));
    }
    // SAFETY: it has the size of a T.
    Ok(unsafe { given.read() })
}

/// # Safety
///
/// `opts` is NULL or points to options as the header describes them, which
/// nothing writes during `'a`.
pub(crate) unsafe fn rules<'a>(opts: *const vcon_check_opts) -> Result<Rules<'a>, Failure> {
    if opts.is_null() {
        return Ok(Rules {
            content_type: None,
            inflated: DEFAULT_INFLATED,
            supported: BTreeSet::new(),
            allow: Allow::default(),
        });
    }
    // SAFETY: the caller's promise.
    let opts = unsafe { sized(opts, "opts") }?;
    if opts.allow & !(VCON_ALLOW_UNVERSIONED | VCON_ALLOW_UNLISTED_MEMBERS) != 0 {
        return Err(usage("allow has a flag this version does not know"));
    }
    let mut supported = BTreeSet::new();
    if opts.n_supported > 0 {
        // SAFETY: the caller's promise.
        let names = unsafe { array(opts.supported, opts.n_supported, "supported") }?;
        for name in names {
            // SAFETY: the caller's promise.
            let name = unsafe { text(*name, "a name in supported") }?;
            supported.insert(
                name.ok_or_else(|| usage("a name in supported is empty"))?
                    .to_owned(),
            );
        }
    }
    Ok(Rules {
        // SAFETY: the caller's promise.
        content_type: unsafe { text(opts.content_type, "content_type") }?,
        inflated: match opts.max_inflated {
            0 => DEFAULT_INFLATED,
            limit => limit,
        },
        supported,
        allow: Allow::default()
            .with_unversioned(opts.allow & VCON_ALLOW_UNVERSIONED != 0)
            .with_unlisted_members(opts.allow & VCON_ALLOW_UNLISTED_MEMBERS != 0),
    })
}

/// # Safety
///
/// `call` is NULL or points to a call as the header describes it, which
/// nothing writes during `'a`.
pub(crate) unsafe fn call<'a>(call: *const vcon_call) -> Result<Call<'a>, Failure> {
    // SAFETY: the caller's promise.
    let call = unsafe { sized(call, "call") }?;
    let mut parties = Vec::new();
    if call.n_parties > 0 {
        // SAFETY: the caller's promise.
        let given: &[vcon_party] = unsafe { array(call.parties, call.n_parties, "parties") }?;
        parties.reserve_exact(given.len());
        for party in given {
            parties.push(Party {
                // SAFETY: the caller's promise.
                sip: unsafe { text(party.sip, "the sip of a party") }?,
                // SAFETY: the caller's promise.
                tel: unsafe { text(party.tel, "the tel of a party") }?,
                // SAFETY: the caller's promise.
                name: unsafe { text(party.name, "the name of a party") }?,
            });
        }
    }
    Ok(Call {
        // SAFETY: the caller's promise.
        uuid: unsafe { text(call.uuid, "uuid") }?,
        created_ms: call.created_ms,
        start_ms: call.start_ms,
        duration_ms: call.duration_ms,
        parties,
        // SAFETY: the caller's promise.
        subject: unsafe { text(call.subject, "subject") }?,
        // SAFETY: the caller's promise.
        disposition: unsafe { text(call.disposition, "disposition") }?,
        // SAFETY: the caller's promise.
        recording_url: unsafe { text(call.recording_url, "recording_url") }?,
        // SAFETY: the caller's promise.
        recording_type: unsafe { text(call.recording_type, "recording_type") }?,
        // SAFETY: the caller's promise.
        recording_sha512: unsafe { bytes(call.recording_sha512, "recording_sha512") }?,
        gzip: call.gzip != 0,
    })
}

/// The bytes of a uuid's text and its NUL.
const UUID_ROOM: usize = 37;

/// # Safety
///
/// `host` is as [`bytes`] asks, and `out` is NULL or points to 37 bytes that
/// may be written.
pub(crate) unsafe fn make_uuid(unix_ms: u64, seq: u16, host: vcon_str, out: *mut c_char) -> c_int {
    if out.is_null() {
        return VCON_USAGE;
    }
    let made = caught(|| {
        // SAFETY: the caller's promise.
        let host = unsafe { text(host, "host") }?.ok_or_else(|| usage("host is empty"))?;
        if unix_ms >> 48 != 0 {
            return Err(usage("unix_ms does not fit 48 bits"));
        }
        let uuid = vcon::write::uuid_v8(unix_ms, seq, host);
        Ok(fixed::<UUID_ROOM>(&uuid.to_string(), &mut false))
    });
    let (text, result) = match made {
        Ok(text) => (text, VCON_OK),
        Err(failure) => ([0; UUID_ROOM], failure.result),
    };
    // SAFETY: not NULL, so 37 bytes that may be written.
    unsafe { out.cast::<[c_char; UUID_ROOM]>().write(text) };
    result
}
