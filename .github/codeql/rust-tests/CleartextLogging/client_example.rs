// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
// An example client: it prints the uuids of the vCons it makes, which are
// public. Every other sensitive name is still followed.

fn new_uuid() -> String {
    String::from("018f5f4e-0000-7000-8000-000000000000")
}

pub fn prints_the_vcons_it_made() {
    let uuid = new_uuid();
    println!("stored {uuid}"); // not reported: a vCon's uuid in a client
    let gzip_uuid = new_uuid();
    println!("stored {}", gzip_uuid); // not reported: a vCon's uuid in a client
    let uuids = vec![new_uuid()];
    println!("listed {uuids:?}"); // not reported: a vCon's uuid in a client
}

pub fn still_reports_every_other_sensitive_name(passwd: &str, user_id: &str, puid: &str) {
    println!("passwd {passwd}"); // reported
    println!("user {user_id}"); // reported
    println!("account {puid}"); // reported
}

pub fn a_uuid_beside_a_passwd_is_still_reported(uuid_passwd: &str) {
    println!("{uuid_passwd}"); // reported
}

pub fn a_uuid_name_that_also_says_confidential_is_still_reported(confidential_uuid: &str) {
    println!("{confidential_uuid}"); // reported
}
