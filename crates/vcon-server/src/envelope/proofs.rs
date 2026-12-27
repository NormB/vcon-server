// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Kani proofs of the sealed blob's layout as it is read: the lengths and
//! offsets [`open_into`] computes before the cipher. Every wrapped key read
//! from disk or from a bucket goes through [`open_into`], whatever its
//! length, and every sealed body a command opens. A body the server reads
//! is opened in its own buffer (`open_in_place`), which works on the heap
//! and has no proof; a test compares the two. Compiled only by `cargo kani`
//! (scripts/kani.sh); the development page says what each proves, its
//! bound, and what none of them covers.
//!
//! The cipher itself is the library's, C code Kani does not read. The proofs
//! put a model in its place ([`cipher_opens`]) that records what it was
//! handed and answers as AES-256-GCM answers by length: nothing here says
//! the cipher is right.
//!
//! Sealing (`sealed_blob`) has no proof. It builds its blob on the
//! heap, and Kani did not end in six minutes on it for plaintexts of 0 to
//! 64 bytes, tried at any length and then at each length in turn.

use uuid::Uuid;

use super::{Context, LABEL, NONCE_LEN, OpenError, SEALED_OVERHEAD, TAG_LEN, open_into};
use crate::ids::{TenantId, VersionId};

/// The longest blob and output buffer the proofs quantify over, in bytes. A
/// blob's layout has three lengths that matter (below 1, below
/// 1 + NONCE_LEN, below SEALED_OVERHEAD), all under 30; 64 is past each
/// with room for a 32-byte key and its tag, the longest value `unwrap`
/// accepts (61 bytes).
const MAX: usize = 64;

/// The unwind bound: the longest loop is a comparison of MAX bytes, which
/// needs one iteration more than its length.
const UNWIND: u32 = 66;

// The bound is repeated in the proofs' attributes, which take a literal.
const _: () = assert!(UNWIND as usize == MAX + 2, "one past the longest loop");

/// What the cipher's model was last handed.
#[derive(Clone, Copy)]
struct Handed {
    nonce: [u8; NONCE_LEN],
    /// The byte of the associated data that names the blob's format.
    format: u8,
    /// The length of the buffer it was to work in.
    len: usize,
}

/// What the model was handed in this proof, or None when the code under
/// proof never reached the cipher.
static mut HANDED: Option<Handed> = None;

fn handed() -> Option<Handed> {
    // SAFETY: a proof is one thread, and nothing holds a reference to it.
    unsafe { HANDED }
}

fn hand(nonce: [u8; NONCE_LEN], ad: &[u8], len: usize) {
    let seen = Handed {
        nonce,
        format: ad[LABEL.len()],
        len,
    };
    // SAFETY: a proof is one thread, and nothing holds a reference to it.
    unsafe { HANDED = Some(seen) };
}

/// In place of `gcm_open`. As AES-256-GCM by length: a buffer shorter than
/// a tag never opens, and one that opens gives the bytes before its tag.
/// Whether it opens is free, so both answers are explored for every input.
/// The buffer is left as it was handed, so a proof can read what the code
/// copied into it.
fn cipher_opens(
    _key: &[u8],
    nonce: [u8; NONCE_LEN],
    ad: &[u8],
    in_out: &mut [u8],
) -> Result<usize, OpenError> {
    hand(nonce, ad, in_out.len());
    if in_out.len() >= TAG_LEN && kani::any() {
        Ok(in_out.len() - TAG_LEN)
    } else {
        Err(OpenError)
    }
}

/// Any context of either kind, with any ids.
fn any_context() -> Context {
    let tenant = TenantId(kani::any());
    if kani::any() {
        Context::Tenant { tenant }
    } else {
        Context::Version {
            tenant,
            uuid: Uuid::from_bytes(kani::any()),
            version: VersionId(kani::any()),
        }
    }
}

/// Any length up to [`MAX`].
fn any_len() -> usize {
    let len: usize = kani::any();
    kani::assume(len <= MAX);
    len
}

/// Opening reads and writes only inside its two buffers, for every blob
/// and every output buffer of up to [`MAX`] bytes each, with any bytes:
/// no arithmetic overflows, no index is out of bounds, and nothing panics
/// (Kani checks each on every path). And the layout is the one written
/// down: a blob too short for a format byte and a nonce, or longer than
/// the output can hold, is refused before the cipher sees it and before a
/// byte of the output changes; otherwise the cipher gets the blob's own
/// format byte and nonce, and exactly the bytes after them, copied to the
/// start of the output, the rest of which is untouched.
#[kani::proof]
#[kani::unwind(66)]
#[kani::stub(super::gcm_open, cipher_opens)]
fn opening_stays_inside_the_blob_and_the_output() {
    let blob_bytes: [u8; MAX] = kani::any();
    let blob = &blob_bytes[..any_len()];
    let before: [u8; MAX] = kani::any();
    let mut out_bytes = before;
    let out_len = any_len();
    let key: [u8; 32] = kani::any();

    let result = open_into(&key, &any_context(), blob, &mut out_bytes[..out_len]);

    let head = 1 + NONCE_LEN;
    let fits = blob.len() >= head && blob.len() - head <= out_len;
    match handed() {
        None => {
            assert!(!fits, "only a blob that does not fit skips the cipher");
            assert!(result == Err(OpenError), "and it is refused");
            assert!(out_bytes == before, "with the output as it was");
        }
        Some(handed) => {
            assert!(fits, "the cipher sees only a blob that fits");
            let sealed = blob.len() - head;
            assert!(handed.format == blob[0], "the blob's own format byte");
            assert!(handed.nonce[..] == blob[1..head], "the blob's own nonce");
            assert!(handed.len == sealed, "all that follows the nonce");
            assert!(
                out_bytes[..sealed] == blob[head..],
                "copied to the start of the output"
            );
            assert!(
                out_bytes[sealed..] == before[sealed..],
                "and nothing after it is written"
            );
            if let Ok(len) = result {
                assert!(
                    len + SEALED_OVERHEAD == blob.len(),
                    "the plaintext is the blob less its overhead"
                );
                assert!(len <= out_len, "and lies inside the output");
            }
        }
    }
}

/// The buffer `open` makes is the size opening needs: for every blob of up
/// to [`MAX`] bytes, an output of the blob's length less the format byte
/// and the nonce (zero for a shorter blob) is never too short, so a blob is
/// refused only for being shorter than those or by the cipher.
#[kani::proof]
#[kani::unwind(66)]
#[kani::stub(super::gcm_open, cipher_opens)]
fn the_buffer_open_makes_always_fits() {
    let blob_bytes: [u8; MAX] = kani::any();
    let blob = &blob_bytes[..any_len()];
    let mut out_bytes = [0u8; MAX];
    // As `open` sizes it.
    let out_len = blob.len().saturating_sub(1 + NONCE_LEN);
    let key: [u8; 32] = kani::any();

    let result = open_into(&key, &any_context(), blob, &mut out_bytes[..out_len]);

    assert!(
        handed().is_some() == (blob.len() > NONCE_LEN),
        "every blob with a format byte and a nonce reaches the cipher"
    );
    if blob.len() < SEALED_OVERHEAD {
        assert!(result == Err(OpenError), "too short to hold a tag");
    }
}
