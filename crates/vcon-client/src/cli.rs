// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The program. It is in the library so that it can use what the library
//! keeps to itself; only `main.rs` calls it, and it is no part of the
//! interface.

mod commands;
mod inputs;
mod report;

use std::process::ExitCode;

use clap::Parser as _;
use rustix::process::{Resource, Rlimit, setrlimit};

/// Runs the program.
#[must_use]
pub fn main() -> ExitCode {
    if let Err(error) = no_core_dumps() {
        let why = format!("core dumps cannot be turned off: {error}");
        let failure = report::Failure::new(report::Exit::Settings, why);
        return report::close("start", report::Members::new(), None, Some(failure));
    }
    commands::Cli::parse().run()
}

/// Keeps the key and the vCons out of core files, and debuggers of the same
/// user out of the process, as vcon-server does for itself.
fn no_core_dumps() -> rustix::io::Result<()> {
    let none = Rlimit {
        current: Some(0),
        maximum: Some(0),
    };
    setrlimit(Resource::Core, none)?;
    #[cfg(target_os = "linux")]
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)?;
    Ok(())
}
