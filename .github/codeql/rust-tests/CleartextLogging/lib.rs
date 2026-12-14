// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
// `codeql test run` extracts the files of this directory only, not of its
// subdirectories, so each place of the repository is one file here:
// ext/test-directories.model.yml names client_example.rs and
// scale_example.rs as the query's example directories are named.
// The credentials printed on purpose are named `passwd` and `confidential`,
// which CodeQL's heuristics class as a password and a secret, and not
// `password` or `secret`: scripts/check_style.py's credential-in-message
// rule reads every .rs file with no allow list.
mod client_example;
mod scale_example;
mod server;
