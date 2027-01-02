// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The vcon-server program. The binary in `main.rs` is a thin front end;
//! everything it runs lives here so tests can drive it.
//!
//! This library is not an API for other crates. It exists for the
//! vcon-server binary, its tests and its fuzz targets, and any release may
//! change it without notice: semver covers the program's command line, HTTP
//! API and data directory, not these modules. To read or check vCons from
//! Rust, use the [vcon](https://docs.rs/vcon) crate.
// The API Guidelines' future-proofing rules are for a public library, which
// this is not (above): its enums and structs are matched and built whole
// by the binary, tests and fuzz targets.
#![allow(
    clippy::exhaustive_enums,
    clippy::exhaustive_structs,
    reason = "an internal library: no semver promise, see the crate docs"
)]
// What needs unsafe code carries an `allow` with the reason, and
// tests/unsafe_census.rs holds how much of it each file has.
#![deny(unsafe_code)]

pub mod access;
#[expect(
    missing_docs,
    missing_debug_implementations,
    clippy::missing_errors_doc,
    reason = "the Rust style rules, met module by module"
)]
pub mod api;
#[expect(
    missing_docs,
    clippy::missing_errors_doc,
    clippy::must_use_candidate,
    reason = "the Rust style rules, met module by module"
)]
pub mod audit;
pub(crate) mod backend;
#[expect(
    missing_docs,
    clippy::missing_errors_doc,
    clippy::multiple_unsafe_ops_per_block,
    reason = "the Rust style rules, met module by module"
)]
pub mod catalog;
pub mod cli_files;
pub mod clock;
pub mod command_line;
#[expect(
    missing_docs,
    clippy::missing_errors_doc,
    clippy::must_use_candidate,
    reason = "the Rust style rules, met module by module"
)]
pub mod commands;
pub mod config;
pub mod consent;
pub mod console;
pub mod crypto;
#[expect(
    missing_docs,
    clippy::missing_errors_doc,
    clippy::must_use_candidate,
    reason = "the Rust style rules, met module by module"
)]
pub mod datadir;
pub mod decryption;
pub mod envelope;
pub mod erasure;
pub(crate) mod export;
pub mod fetch;
#[cfg(feature = "fleet")]
pub mod fleet;
pub mod formats;
pub mod fs;
pub(crate) mod holds;
pub mod ids;
#[cfg(feature = "fleet")]
pub mod inventory;
#[cfg(test)]
mod json_memory_tests;
pub mod key_wrap;
pub mod limits;
#[allow(
    dead_code,
    reason = "the library's live helpers read the deadline, and the configuration tables are \
              the integration tests'"
)]
#[cfg(test)]
#[path = "../tests/support/live_deadline.rs"]
pub(crate) mod live_deadline;
pub(crate) mod lock_rank;
pub mod masked;
pub mod mcp;
pub mod metrics;
pub(crate) mod perf_inputs;
pub mod person;
pub mod plain_http;
pub mod query;
pub(crate) mod ready;
pub mod recording_law;
pub mod retention;
pub mod reveal;
pub mod roles;
pub mod runtime;
pub mod seal;
pub mod search;
pub(crate) mod secret_file;
#[expect(
    clippy::missing_errors_doc,
    clippy::must_use_candidate,
    reason = "the Rust style rules, met module by module"
)]
pub mod serve;
pub mod session;
pub mod settings;
pub mod signature;
pub(crate) mod small_json;
pub mod stderr;
#[expect(
    missing_docs,
    missing_debug_implementations,
    clippy::missing_errors_doc,
    clippy::must_use_candidate,
    reason = "the Rust style rules, met module by module"
)]
// Its one undocumented panic is in code built only for tests.
#[cfg_attr(
    test,
    expect(
        clippy::missing_panics_doc,
        reason = "the Rust style rules, met module by module"
    )
)]
pub mod store;
#[cfg(test)]
#[path = "../tests/support/stub_server.rs"]
pub(crate) mod stub_server;
#[expect(
    missing_docs,
    missing_debug_implementations,
    clippy::missing_errors_doc,
    clippy::must_use_candidate,
    reason = "the Rust style rules, met module by module"
)]
// Its one undocumented panic is in code built only for tests.
#[cfg_attr(
    test,
    expect(
        clippy::missing_panics_doc,
        reason = "the Rust style rules, met module by module"
    )
)]
pub mod tenants;
pub mod tls;
mod toml_file;
// Its documentation is the module's own, whose links name its parts.
#[cfg(feature = "tui")]
pub mod tui;
