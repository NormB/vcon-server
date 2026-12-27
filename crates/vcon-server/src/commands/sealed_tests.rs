// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Tests of the custodian's commands: the files they make, and what their
//! reports claim.

use std::os::unix::fs::PermissionsExt as _;

use super::{
    KeyFileError, Keygen, OpenError, PassphraseFrom, Path, PathBuf, Restore, RestoreError,
    SALVAGED, SealedError, Standing, Value, Verify, Write, crypto, json, keygen, keys, restore,
    seal_key, verify, write_new,
};
use crate::seal::restore::tests::{files, key, sealed_files, server, signers, whole};

/// A directory with a sealed backup and the keys it needs, as files.
struct World {
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> World {
        let world = World {
            dir: tempfile::tempdir().expect("dir"),
        };
        let private = key().file(None).expect("written");
        write_new(&world.at("a.key"), 0o600, &private).expect("written");
        let public = keys::signing_public_file(&server().public);
        write_new(&world.at("server.pub"), 0o644, &public).expect("written");
        std::fs::write(world.at("backup"), whole()).expect("written");
        world
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn verify(&self) -> Verify {
        Verify {
            backup: self.at("backup"),
            signers: vec![self.at("server.pub")],
            newest: None,
            recipients: Vec::new(),
        }
    }

    fn restore(&self) -> Restore {
        Restore {
            backup: self.at("backup"),
            to: Some(self.at("restored")),
            key: self.at("a.key"),
            passphrase: PassphraseFrom::None,
            signers: vec![self.at("server.pub")],
            unknown_signer: false,
            salvage: false,
            newest: None,
        }
    }

    /// The receipt of `backup`, kept in the file `name`.
    fn keep_receipt(&self, name: &str, backup: &[u8]) -> PathBuf {
        let (_, receipt) = restore::verify(backup, &signers()).expect("verifies");
        let path = self.at(name);
        std::fs::write(&path, serde_json::to_vec(&receipt).expect("JSON")).expect("written");
        path
    }
}

/// Runs a command, and gives its report and how it ended.
fn run(
    command: impl FnOnce(&mut dyn Write) -> Result<(), SealedError>,
) -> (Value, Result<(), SealedError>) {
    let mut out = Vec::new();
    let done = command(&mut out);
    let said = match out.is_empty() {
        true => Value::Null,
        false => serde_json::from_slice(&out).expect("one line of JSON"),
    };
    (said, done)
}

fn mode(path: &Path) -> u32 {
    let of = std::fs::metadata(path).expect("a file");
    of.permissions().mode() & 0o777
}

#[test]
fn keygen_makes_a_private_file_for_its_owner_and_a_public_one() {
    let dir = tempfile::tempdir().expect("dir");
    let phrase = dir.path().join("phrase");
    std::fs::write(&phrase, "correct horse battery\n").expect("written");
    std::fs::set_permissions(&phrase, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    let from = PassphraseFrom::File(phrase);
    let out = dir.path().join("a.key");
    let request = Keygen {
        out: out.clone(),
        signing: false,
        passphrase: from.clone(),
    };
    let (said, done) = run(|to| keygen(&request, to));
    done.expect("made");
    assert_eq!(mode(&out), 0o600, "the private file is its owner's alone");
    let public = std::fs::read(dir.path().join("a.key.pub")).expect("the public file");
    let id = keys::parse_seal_public(&public).expect("a public key").id();
    assert_eq!(said["id"], id.to_string(), "the id to compare");
    let private = seal_key(&out, &from).expect("opens with its passphrase");
    assert_eq!(private.public.id(), id, "the two files are one key");
    assert!(
        matches!(
            seal_key(&out, &PassphraseFrom::None),
            Err(SealedError::KeyFile(_, KeyFileError::NeedsPassphrase))
        ),
        "and not without it"
    );
    assert!(
        matches!(
            run(|to| keygen(&request, to)).1,
            Err(SealedError::Write(..))
        ),
        "a key that is there is never replaced"
    );
}

#[test]
fn keygen_makes_a_servers_signing_key() {
    let dir = tempfile::tempdir().expect("dir");
    let out = dir.path().join("s.key");
    let request = Keygen {
        out: out.clone(),
        signing: true,
        passphrase: PassphraseFrom::None,
    };
    let (said, done) = run(|to| keygen(&request, to));
    done.expect("made");
    let text = keys::read_private(&out, "backup.signing_key").expect("passes the rule");
    let signer = keys::parse_signer(&text).expect("a signing key");
    assert_eq!(
        said["id"],
        crypto::signer_id(&signer.public).to_string(),
        "its id"
    );
    assert_eq!(said["kind"], "signing", "which kind it is");
}

/// A private file whose public half could not be written, or the other way
/// round, would be a key nobody can use, or one nobody can open.
#[test]
fn keygen_leaves_both_files_or_neither() {
    let dir = tempfile::tempdir().expect("dir");
    let out = dir.path().join("a.key");
    std::fs::write(&out, "someone's key").expect("written");
    let request = Keygen {
        out: out.clone(),
        signing: false,
        passphrase: PassphraseFrom::None,
    };
    run(|to| keygen(&request, to)).1.expect_err("refused");
    assert!(!dir.path().join("a.key.pub").exists(), "no public file");
    assert_eq!(
        std::fs::read(&out).expect("there"),
        b"someone's key",
        "and the private file is as it was"
    );
}

/// The report says what was not looked at, not only what was found right.
#[test]
fn verify_claims_what_public_keys_show_and_no_more() {
    let world = World::new();
    let (said, done) = run(|to| verify(&world.verify(), to));
    done.expect("verifies");
    assert_eq!(
        said["checks"],
        json!({
            "signed_by_the_signer": "proven",
            "whole_and_unchanged": "proven",
            "sealed_to_the_recipients_given": "not checked",
            "not_older_than_the_receipt": "not checked",
            "opens_with_a_private_key": "not checked",
            "opens_under_the_root_key": "not checked",
        }),
        "each check by name"
    );
    assert_eq!(
        said["needs_root"]["key"], "0123456789abcdef",
        "the key that must be kept is named"
    );
    assert_eq!(
        said["recipients"],
        json!([key().public.id().to_string()]),
        "whom it is sealed to"
    );
}

/// M6: a recipient swapped in the server's configuration.
#[test]
fn verify_refuses_a_backup_sealed_to_other_keys_than_asked() {
    let world = World::new();
    let mine = key().public.id().to_string();
    let other = "ab".repeat(48);
    for (recipients, right) in [
        (vec![mine.clone()], true),
        (vec![other.clone()], false),
        (vec![mine, other], false),
    ] {
        let request = Verify {
            recipients,
            ..world.verify()
        };
        let (said, done) = run(|to| verify(&request, to));
        let word = &said["checks"]["sealed_to_the_recipients_given"];
        if right {
            done.expect("exactly these");
            assert_eq!(word, "proven", "said");
        } else {
            assert!(matches!(done, Err(SealedError::Recipients)), "{done:?}");
            assert_eq!(word, "not proven", "said, with the ids found");
        }
    }
    let request = Verify {
        recipients: vec!["short".to_owned()],
        ..world.verify()
    };
    assert!(
        matches!(
            run(|to| verify(&request, to)).1,
            Err(SealedError::NotAnId(_))
        ),
        "a text that is no id"
    );
}

/// T6: verify and restore refuse a backup the receipt does not allow, and
/// restore gives it no name.
#[test]
fn a_backup_that_does_not_follow_the_receipt_is_refused() {
    let world = World::new();
    let backup = std::fs::read(world.at("backup")).expect("there");
    // Another backup with the same number: a branch.
    let receipt = world.keep_receipt("other.receipt", &whole());
    let request = Verify {
        newest: Some(receipt.clone()),
        ..world.verify()
    };
    let (said, done) = run(|to| verify(&request, to));
    assert!(
        matches!(done, Err(SealedError::Standing(Standing::Fork))),
        "{done:?}"
    );
    assert_eq!(
        said["checks"]["not_older_than_the_receipt"], "not proven",
        "said"
    );
    let request = Restore {
        newest: Some(receipt),
        ..world.restore()
    };
    let (_, done) = run(|to| restore(&request, to));
    assert!(matches!(done, Err(SealedError::Standing(_))), "{done:?}");
    assert!(!world.at("restored").exists(), "nothing has the name");
    assert!(!world.at("restored.partial").exists(), "nothing is left");
    // Its own.
    let request = Verify {
        newest: Some(world.keep_receipt("own.receipt", &backup)),
        ..world.verify()
    };
    let (said, done) = run(|to| verify(&request, to));
    done.expect("the receipt's own backup");
    assert_eq!(
        said["checks"]["not_older_than_the_receipt"], "proven",
        "said"
    );
}

#[test]
fn a_receipt_that_was_changed_is_refused() {
    let world = World::new();
    let backup = std::fs::read(world.at("backup")).expect("there");
    let path = world.keep_receipt("receipt", &backup);
    let text = std::fs::read_to_string(&path).expect("there");
    let changed = text.replace("\\\"number\\\":1", "\\\"number\\\":2");
    assert_ne!(changed, text, "the case changes the number");
    std::fs::write(&path, changed).expect("written");
    let request = Verify {
        newest: Some(path),
        ..world.verify()
    };
    assert!(
        matches!(
            run(|to| verify(&request, to)).1,
            Err(SealedError::Receipt(..))
        ),
        "its signature is checked first"
    );
}

#[test]
fn a_restore_writes_the_directory_and_says_what_is_left_to_check() {
    let world = World::new();
    let (said, done) = run(|to| restore(&world.restore(), to));
    done.expect("restores");
    assert_eq!(files(&world.at("restored")).len(), 4, "the files");
    assert_eq!(
        said["checks"],
        json!({
            "signed_by_the_signer": "proven",
            "whole_and_unchanged": "proven",
            "not_older_than_the_receipt": "not checked",
            "opens_with_a_private_key": "proven",
            "every_file_as_it_was_read": "proven",
            "opens_under_the_root_key": "not checked",
        }),
        "each check by name"
    );
}

#[test]
fn a_rehearsal_writes_nothing() {
    let world = World::new();
    let before = files(world.dir.path());
    let request = Restore {
        to: None,
        ..world.restore()
    };
    let (said, done) = run(|to| restore(&request, to));
    done.expect("opens");
    assert_eq!(said["to"], Value::Null, "no directory");
    assert_eq!(
        said["checks"]["opens_with_a_private_key"], "proven",
        "the key works"
    );
    assert!(files(world.dir.path()) == before, "nothing was written");
}

/// B3: the emergency exit is asked for by name, writes the files, and ends
/// in an error that says what is not proven.
#[test]
fn an_unknown_signer_is_never_taken_in_silence() {
    let world = World::new();
    let request = Restore {
        signers: Vec::new(),
        ..world.restore()
    };
    let (_, done) = run(|to| restore(&request, to));
    assert!(
        matches!(
            done,
            Err(SealedError::Restore(RestoreError::Open(
                OpenError::UnknownSigner(_)
            )))
        ),
        "no signer given is not the same as asking for any"
    );
    let request = Restore {
        signers: Vec::new(),
        unknown_signer: true,
        ..world.restore()
    };
    let (said, done) = run(|to| restore(&request, to));
    assert!(
        matches!(done, Err(SealedError::OriginNotProven)),
        "{done:?}"
    );
    assert_eq!(
        said["checks"]["signed_by_the_signer"], "not checked",
        "said in the report too"
    );
    assert!(world.at("restored").is_dir(), "the files are there");
    let request = Restore {
        backup: "-".into(),
        ..request
    };
    assert!(
        matches!(
            run(|to| restore(&request, to)).1,
            Err(SealedError::NeedsAFile(_))
        ),
        "from a file only"
    );
}

/// The mark is no file of the backup's, so it says so under another name.
#[test]
fn a_backup_with_files_named_as_the_mark_is_salvaged_beside_it() {
    let world = World::new();
    let held: [(&str, &[u8]); 3] = [
        ("SALVAGED-1.json", b"one"),
        (SALVAGED, b"whole, they say"),
        ("notes", b"a note"),
    ];
    let mut damaged = sealed_files(&held);
    let end = damaged.len();
    damaged[end - 1] ^= 1;
    std::fs::write(world.at("backup"), &damaged).expect("written");
    let request = Restore {
        salvage: true,
        ..world.restore()
    };
    let (said, done) = run(|to| restore(&request, to));
    assert!(matches!(done, Err(SealedError::Incomplete)), "{done:?}");
    assert_eq!(said["mark"], "SALVAGED-2.json", "{said}");
    let mut wanted: Vec<(String, Vec<u8>)> = held
        .iter()
        .map(|(name, content)| ((*name).to_owned(), content.to_vec()))
        .collect();
    wanted.push((
        "SALVAGED-2.json".to_owned(),
        format!("{said}\n").into_bytes(),
    ));
    wanted.sort();
    assert_eq!(
        files(&world.at("restored")),
        wanted,
        "every file of the backup, and the report"
    );
}

/// H4: what is salvaged carries its mark, and the command never succeeds.
#[test]
fn a_salvaged_directory_says_what_it_is() {
    let world = World::new();
    let mut damaged = std::fs::read(world.at("backup")).expect("there");
    let end = damaged.len();
    damaged[end - 1] ^= 1;
    std::fs::write(world.at("backup"), &damaged).expect("written");
    run(|to| restore(&world.restore(), to))
        .1
        .expect_err("a restore refuses it");
    let request = Restore {
        salvage: true,
        ..world.restore()
    };
    let (said, done) = run(|to| restore(&request, to));
    assert!(matches!(done, Err(SealedError::Incomplete)), "{done:?}");
    assert!(
        said["warning"]
            .as_str()
            .is_some_and(|w| w.contains("any recipient could have made")),
        "{said}"
    );
    let mark = std::fs::read(world.at("restored").join(SALVAGED)).expect("the mark");
    assert_eq!(
        serde_json::from_slice::<Value>(&mark).expect("JSON"),
        said,
        "the same report, in the directory"
    );
}
