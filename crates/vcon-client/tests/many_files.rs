// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A folder of 10,000 vCons is stored with the memory of one.

mod common;

use std::process::Stdio;

use common::{Server, vcon_with};

const FILES: u64 = 10_000;

/// The least a vCon here is long: together they are 40 MB, so a program that
/// keeps them is told from one that does not.
const LENGTH: usize = 4096;

fn folder(path: &std::path::Path, numbers: std::ops::Range<u64>) {
    std::fs::create_dir(path).expect("a folder");
    let text = "x".repeat(LENGTH);
    for n in numbers {
        std::fs::write(path.join(format!("{n}.vcon")), vcon_with(n, &text)).expect("written");
    }
}

/// The most memory the process has had, in KiB.
fn peak(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?;
    line.trim().trim_end_matches(" kB").parse().ok()
}

/// Stores the folder, and gives the peak of the program's memory.
fn stored(server: &Server, calls: &str, count: u64) -> u64 {
    let log = std::fs::File::create(server.path("report")).expect("a file");
    let mut child = server
        .program()
        .args(["store", "--journal"])
        .arg(server.path("journal"))
        .arg(server.path(calls))
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .expect("it runs");
    let mut most = 0;
    while child.try_wait().expect("it runs").is_none() {
        most = most.max(peak(child.id()).unwrap_or(0));
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let report = std::fs::read_to_string(server.path("report")).expect("the report");
    let report: serde_json::Value = serde_json::from_str(&report).expect("JSON");
    assert_eq!(report["stored"], count, "all of them: {report}");
    most
}

#[test]
fn ten_thousand_files_take_the_memory_of_a_few() {
    let server = Server::start();
    folder(&server.path("few"), 0..20);
    folder(&server.path("many"), 20..20 + FILES);
    let few = stored(&server, "few", 20);
    let many = stored(&server, "many", FILES);
    assert!(few > 0, "the memory was read");
    assert!(
        many < few + 6 * 1024,
        "20 files took {few} KiB, {FILES} took {many} KiB"
    );
}
