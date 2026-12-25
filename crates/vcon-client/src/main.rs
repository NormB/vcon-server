// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The command `vcon-client`. The crate's README describes it.
#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    vcon_client::cli::main()
}
