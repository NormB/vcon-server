// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Any bytes where a custodian's commands read a sealed backup: the header
//! and the chunks as they stand, the records inside the chunks, the
//! statement, the manifest, a receipt and the key files. None may panic or
//! take memory for a length it only states, and no path the records name
//! leaves the directory.
#![no_main]

use std::io::{self, Read};

use libfuzzer_sys::fuzz_target;
use vcon_server::seal::header::Header;
use vcon_server::seal::journal::Receipt;
use vcon_server::seal::keys::{self, SealKey, Verifier};
use vcon_server::seal::manifest::{Manifest, Statement};
use vcon_server::seal::records::{self, RecordIn, Sink};
use vcon_server::seal::stream::Chunks;

struct Bytes<'b>(&'b [u8]);

impl Read for Bytes<'_> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        self.0.read(to)
    }
}

impl RecordIn for Bytes<'_> {
    fn record_begins(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Holds each path to staying below the directory it is restored in.
struct Below;

impl Below {
    fn check(path: &str) -> io::Result<()> {
        let mut parts = std::path::Path::new(path).components();
        assert!(
            parts.all(|part| matches!(part, std::path::Component::Normal(_))),
            "a path that leaves the directory reached the sink"
        );
        Ok(())
    }
}

impl Sink for Below {
    fn begin(&mut self, path: &str) -> io::Result<()> {
        Below::check(path)
    }
    fn data(&mut self, _: &[u8]) -> io::Result<()> {
        Ok(())
    }
    fn end(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn dropped_file(&mut self, path: &str) -> io::Result<()> {
        Below::check(path)
    }
    fn dropped_tenant(&mut self, path: &str) -> io::Result<()> {
        Below::check(path)
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((what, data)) = data.split_first() else {
        return;
    };
    match what % 4 {
        0 => {
            let mut from = data;
            if let Ok(header) = Header::read(&mut from) {
                assert!(
                    header.verify(&[]).is_err(),
                    "no signer is known, so no header passes"
                );
                let mut chunks = Chunks::new(from, header);
                if chunks.skip().is_ok() {
                    let _ = chunks.finish(None);
                }
            }
        }
        1 => {
            if let Ok(read) = records::read(&mut Bytes(data), &mut Below) {
                let _ = Manifest::parse(&read.manifest, &read.totals);
            }
        }
        2 => {
            let _ = Statement::parse(data);
            if let Ok(receipt) = serde_json::from_slice::<Receipt>(data) {
                let _ = receipt.read();
            }
        }
        _ => {
            let _ = keys::parse_seal_public(data);
            let _ = Verifier::parse(data);
            let _ = SealKey::parse(data, &mut || None);
        }
    }
});
