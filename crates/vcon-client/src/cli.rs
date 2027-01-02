// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The program. It is in the library so that it can use what the library
//! keeps to itself; only `main.rs` calls it, and it is no part of the
//! interface.

mod command_line;
mod commands;
mod inputs;
mod person;
mod report;

use std::process::ExitCode;

use clap::{CommandFactory as _, Parser as _};
use rustix::process::{Resource, Rlimit, setrlimit};

/// Runs the program.
#[must_use]
pub fn main() -> ExitCode {
    if let Err(error) = no_core_dumps() {
        let why = format!("core dumps cannot be turned off: {error}");
        let failure = report::Failure::new(report::Exit::Settings, why);
        return report::close("start", report::Members::new(), None, Some(failure));
    }
    let words: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    if let Some(why) = command_line::refused_word(&words) {
        commands::Cli::command()
            .error(clap::error::ErrorKind::ValueValidation, why)
            .exit();
    }
    commands::Cli::try_parse()
        .unwrap_or_else(|error| command_line::refusal(error).exit())
        .run()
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
