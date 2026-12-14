// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
// The server: a vCon's uuid is sealed in the catalogs and never reaches a
// log (check_style.py's uuid-in-message rule), so the query still follows
// it here.

fn vcon_uuid() -> String {
    String::from("018f5f4e-0000-7000-8000-000000000000")
}

pub fn a_server_uuid_is_still_reported() {
    let uuid = vcon_uuid();
    println!("{uuid}"); // reported
}

pub fn a_server_passwd_is_still_reported(passwd: &str) {
    println!("{passwd}"); // reported
}
