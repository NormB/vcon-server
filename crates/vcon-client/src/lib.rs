// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
// The crate's page on docs.rs is its README, so the example there is built
// as a doc test.
#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

#[cfg(not(unix))]
compile_error!("vcon-client is for Unix: it checks who can read the file of the key");

mod check;
#[cfg(feature = "cli")]
#[doc(hidden)]
pub mod cli;
mod client;
mod error;
mod http;
mod journal;
mod key;
mod settings;
mod tls;
mod toml_file;

pub use check::{Checked, Rules, Warning, check};
pub use client::{Client, Entry, Fetched, Filter, Found, List, Page, Stored, Unread, Verified};
pub use error::{Error, Problem};
pub use journal::{Confirmed, Journal, JournalError, Records};
pub use key::Key;
pub use settings::{ClientFile, Options, read_ca};
pub use tls::Profile;
pub use uuid::Uuid;
pub use vcon::Form;
pub use vcon::rules::{Allow, Version};
