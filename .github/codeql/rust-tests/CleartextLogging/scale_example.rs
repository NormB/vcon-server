// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
// The scale harness: it prints the uuids of the vCons it synthesizes.

pub fn random_uuid() -> String {
    String::from("018f5f4e-0000-4000-8000-000000000000")
}

pub fn prints_a_synthesized_vcon() {
    println!("made {}", random_uuid()); // not reported: a vCon's uuid in the harness
}

pub fn still_reports_a_passwd(passwd: &str) {
    println!("{passwd}"); // reported
}
