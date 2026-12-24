// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A panic on demand, to show that none reaches the caller. Only the build
//! of `scripts/libvcon.sh panic` has it: no feature turns it on.

use std::sync::atomic::{AtomicBool, Ordering};

static NEXT: AtomicBool = AtomicBool::new(false);

/// Makes the next call that can fail panic.
///
/// cbindgen:ignore
#[unsafe(no_mangle)]
pub extern "C" fn vcon_test_panic_next() {
    NEXT.store(true, Ordering::Relaxed);
}

pub(crate) fn trip() {
    assert!(!NEXT.swap(false, Ordering::Relaxed), "planted panic");
}
