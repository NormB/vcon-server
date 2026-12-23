// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The binary starts: it prints its version and refuses an unknown flag.

use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_vcon-server"))
        .args(args)
        .output()
        .expect("the binary runs")
}

#[test]
fn version_flag_prints_name_and_version() {
    let out = run(&["--version"]);
    assert!(out.status.success(), "exit status {:?}", out.status);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("vcon-server {}\n", vcon_server::crypto::version_text()),
        "--version prints the binary's name, the package version and the cryptographic library"
    );
    let second = String::from_utf8_lossy(&out.stdout);
    let second = second.lines().nth(1).expect("a second line");
    let library = if cfg!(feature = "openssl") {
        "cryptography: OpenSSL "
    } else {
        "cryptography: AWS-LC; catalogs: OpenSSL "
    };
    assert!(
        second.starts_with(library),
        "it names the library of this build: {second}"
    );
}

#[test]
fn the_short_version_flag_prints_one_line() {
    let out = run(&["-V"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        concat!("vcon-server ", env!("CARGO_PKG_VERSION"), "\n"),
        "-V prints the name and the version alone, for a script"
    );
}

#[test]
fn unknown_arguments_are_refused_with_usage() {
    let out = run(&["--no-such-flag"]);
    assert_eq!(out.status.code(), Some(2), "clap exits 2 on a usage error");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("Usage: vcon-server"),
        "a usage error prints the usage line"
    );
}
