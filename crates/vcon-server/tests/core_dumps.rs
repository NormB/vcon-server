// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Core dumps are turned off for the whole process, so this file is its own
//! test binary.

use rustix::process::DumpableBehavior::{Dumpable, NotDumpable};
use rustix::process::{Resource, Rlimit, dumpable_behavior, getrlimit};

#[test]
fn turning_core_dumps_off_clears_the_dumpable_flag_and_the_core_limit() {
    assert_eq!(dumpable_behavior(), Ok(Dumpable), "dumpable before");
    vcon_server::envelope::disable_core_dumps().expect("core dumps off");
    assert_eq!(dumpable_behavior(), Ok(NotDumpable), "dumpable after");
    let none = Rlimit {
        current: Some(0),
        maximum: Some(0),
    };
    assert_eq!(getrlimit(Resource::Core), none, "core size limit");
}
