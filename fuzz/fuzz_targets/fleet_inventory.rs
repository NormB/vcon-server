// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Any bytes as a server's answer to `GET /admin/inventory`, as
//! `vcon-server fleet inventory` reads it: it never panics, and no text it
//! keeps holds a control character or passes 256 bytes.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let Ok(member) = vcon_server::fleet::read_inventory(bytes) else {
        return;
    };
    let texts = [
        &member.instance_id,
        &member.archive_id,
        &member.hostname,
        &member.fleet_group,
        &member.version,
        &member.commit,
        &member.catalog_backend,
    ];
    let kept = texts.into_iter().flatten().chain(&member.expiring).chain(
        member
            .certificates
            .iter()
            .flat_map(|c| std::iter::once(&c.plane).chain(&c.key_algorithm)),
    );
    for text in kept {
        assert!(
            !text.chars().any(char::is_control) && text.len() <= 256,
            "a kept text is not clean: {text:?}"
        );
    }
});
