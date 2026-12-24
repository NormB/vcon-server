// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Tests of salvage: one damaged chunk costs the files in it, not the
//! backup.

use std::io::Cursor;
use std::path::Path;

use super::{NewDirectory, SalvageError, Salvaged, Signers, salvage};
use crate::seal::restore::tests::{files, key, sealed_files, signers, whole};
use crate::seal::stream::CHUNK_LEN;

const FULL: usize = 17 + CHUNK_LEN + 16;
const HEADER: usize = 101 + 1773 + 48 + 4627;

/// Six files of 700,000 bytes over five chunks, then the registry.
fn large() -> Vec<u8> {
    let content: Vec<Vec<u8>> = (0..6).map(|n| vec![n; 700_000]).collect();
    let names = ["f0", "f1", "f2", "f3", "f4", "f5"];
    let files: Vec<(&str, &[u8])> = names
        .into_iter()
        .zip(content.iter().map(Vec::as_slice))
        .collect();
    sealed_files(&files)
}

fn save(bytes: &[u8], to: &Path) -> Result<Salvaged, SalvageError> {
    let mut directory = NewDirectory::begin(to).expect("begun");
    let signers = signers();
    let found = salvage(
        &mut Cursor::new(bytes),
        key(),
        Signers::Known(&signers),
        &mut directory,
    )?;
    directory.publish().expect("published");
    Ok(found)
}

fn saved_names(to: &Path) -> Vec<String> {
    files(to).into_iter().map(|(name, _)| name).collect()
}

#[test]
fn an_undamaged_backup_is_saved_whole() {
    let dir = tempfile::tempdir().expect("dir");
    let to = dir.path().join("saved");
    let found = save(&whole(), &to).expect("saved");
    assert_eq!(
        saved_names(&to),
        [
            "registry.key",
            "server.sqlite",
            "tenants/a1/catalog.sqlite",
            "tenants/a1/objects/0f/01",
        ],
        "what a restore gives"
    );
    assert_eq!(found.files, 4, "without those of the tenant taken back");
    assert!(
        found.damaged.is_empty() && found.lost_chunks.is_empty(),
        "nothing is lost: {found:?}"
    );
}

/// H4: a chunk lost at any place, first and last included.
#[test]
fn a_lost_chunk_costs_only_the_files_in_it() {
    let bytes = large();
    // Which files lie, in part, in each chunk: 700,000 bytes and some 70 of
    // framing for each.
    let in_chunk = |chunk: usize, file: usize| {
        let (from, to) = (file * 700_070, (file + 1) * 700_070);
        from < (chunk + 1) * (CHUNK_LEN - 4) && to > chunk * (CHUNK_LEN - 4)
    };
    for chunk in 0..5 {
        let mut damaged = bytes.clone();
        damaged[HEADER + chunk * FULL + 5000] ^= 1;
        let dir = tempfile::tempdir().expect("dir");
        let to = dir.path().join("saved");
        let found = save(&damaged, &to).expect("saved");
        assert_eq!(found.lost_chunks, [chunk as u64], "the chunk is named");
        let kept: Vec<String> = (0..6)
            .filter(|&file| !in_chunk(chunk, file))
            .map(|file| format!("f{file}"))
            .collect();
        assert_eq!(saved_names(&to), kept, "chunk {chunk} lost");
        for (name, content) in files(&to) {
            let n = name.as_bytes()[1] - b'0';
            assert!(
                content.len() == 700_000 && content.iter().all(|&b| b == n),
                "{name} is whole"
            );
        }
        assert!(
            found.damaged.iter().all(|name| !kept.contains(name)),
            "no file is both saved and lost"
        );
    }
}

/// The last flag and the length are in clear: damage there costs nothing.
#[test]
fn a_damaged_frame_is_made_up_for() {
    let bytes = large();
    for (at, case) in [
        (HEADER, "the first chunk's flag"),
        (HEADER + 2, "its length"),
        (HEADER + 4 * FULL, "the last chunk's flag"),
        (HEADER + 4 * FULL + 2, "its length"),
    ] {
        let mut damaged = bytes.clone();
        damaged[at] ^= 1;
        let dir = tempfile::tempdir().expect("dir");
        let found = save(&damaged, &dir.path().join("saved")).expect("saved");
        assert_eq!(found.files, 6, "{case}: every file");
    }
}

#[test]
fn a_damaged_header_is_read_from_its_second_copy() {
    let mut damaged = large();
    damaged[60] ^= 1;
    let dir = tempfile::tempdir().expect("dir");
    let found = save(&damaged, &dir.path().join("saved")).expect("saved");
    assert!(found.second_header, "it says so");
    assert_eq!(found.files, 6, "every file");
}

#[test]
fn a_backup_cut_short_gives_the_files_before_the_cut() {
    let bytes = large();
    let dir = tempfile::tempdir().expect("dir");
    let to = dir.path().join("saved");
    let found = save(&bytes[..HEADER + 2 * FULL + 10], &to).expect("saved");
    assert_eq!(saved_names(&to), ["f0", "f1"], "those in two chunks");
    assert_eq!(found.damaged, ["f2"], "the one that was cut");
    assert_eq!(found.held, None, "how many there were is not known");
}

#[test]
fn two_backups_joined_and_one_without_a_header_are_refused() {
    let (one, two) = (large(), large());
    let dir = tempfile::tempdir().expect("dir");
    let half = HEADER + 2 * FULL;
    let joined = [&one[..half], &two[half..]].concat();
    assert!(
        matches!(
            save(&joined, &dir.path().join("saved")),
            Err(SalvageError::TwoBackups)
        ),
        "each half has a whole header"
    );
    let mut none = one;
    none[60] ^= 1;
    let end = none.len();
    none[end - 1] ^= 1;
    assert!(
        matches!(
            save(&none, &dir.path().join("saved")),
            Err(SalvageError::Open(_))
        ),
        "no header is left"
    );
}
