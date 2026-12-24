// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Sealed backups end to end: made by the server's command, opened by the
//! custodian's, checked by the operator's. Each threat of the security
//! page's table has its test here or in seal/.

use std::os::unix::fs::PermissionsExt as _;

use serde_json::Value;

use super::{
    CommandError, Config, Hex, Journal, NotSealed, OpensWith, Path, PathBuf, SCRATCH, Sealing,
    Source, Tenants, json, needing_old_root, root_named, seals,
};
use crate::commands::sealed::{self, Keygen, PassphraseFrom, Restore, SealedError, Verify};
use crate::commands::{Command, run};
use crate::ids::TenantId;
use crate::seal::manifest::Standing;
use crate::store::Caller;

/// A server's data directory, its keys, and two custodians'.
struct World {
    dir: tempfile::TempDir,
    config: Config,
}

impl World {
    /// Nothing about backups is in the configuration but what `backup`, the
    /// lines of its table, says.
    fn new() -> World {
        let dir = tempfile::tempdir().expect("dir");
        let data = dir.path().join("data");
        std::fs::create_dir(&data).expect("data");
        let master = dir.path().join("master.key");
        std::fs::write(&master, [0x5a; 32]).expect("the master key");
        std::fs::set_permissions(&master, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        let config = crate::config::parse(&format!(
            "listen = \"127.0.0.1:1\"\ndata_dir = {data:?}\nmaster_key = {master:?}\n\
             [tls]\ncert = \"c\"\nkey = \"k\"\n"
        ))
        .expect("a configuration");
        let world = World { dir, config };
        for name in ["a", "b", "server"] {
            let request = Keygen {
                out: world.at(name),
                signing: name == "server",
                passphrase: PassphraseFrom::None,
            };
            sealed::keygen(&request, &mut Vec::new()).expect("a key");
        }
        world.tenant("acme");
        world
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn run(&self, command: &Command) -> Result<Vec<Value>, CommandError> {
        run_with(&self.config, command)
    }

    /// A tenant with one vCon.
    fn tenant(&self, name: &str) {
        let made = self
            .run(&Command::TenantCreate {
                name: name.to_owned(),
                retention: None,
            })
            .expect("made");
        let id = TenantId::parse(made[0]["id"].as_str().expect("an id")).expect("an id");
        let key = crate::envelope::Key::load_master(&self.at("master.key")).expect("the key");
        let tenants = Tenants::open_beside(
            &self.config.data_dir,
            key,
            std::sync::Arc::new(crate::fs::OsFs),
            std::sync::Arc::new(crate::clock::SystemClock),
        )
        .expect("opens");
        let caller = Caller {
            key: crate::ids::KeyId([1; 8]),
        };
        let (found, body) =
            crate::store::testing::vcon("01a07da8-c2bb-83e5-b9a2-279000000000", name);
        let store = tenants.store(id).expect("store");
        store.create(&caller, &found, &body).expect("stored");
    }

    fn how(&self) -> Sealing {
        Sealing {
            seal_to: vec![self.at("a.pub"), self.at("b.pub")],
            single_recipient: false,
            signing_key: Some(self.at("server")),
            receipt: None,
        }
    }

    fn seal(&self, name: &str) -> Value {
        self.run(&Command::SealBackup {
            to: self.at(name),
            how: Sealing {
                receipt: Some(self.at(&format!("{name}.receipt"))),
                ..self.how()
            },
        })
        .expect("sealed")
        .remove(0)
    }

    fn restore(&self, name: &str, key: &str) -> Restore {
        Restore {
            backup: self.at(name),
            to: Some(self.at(&format!("{name}-restored"))),
            key: self.at(key),
            passphrase: PassphraseFrom::None,
            signers: vec![self.at("server.pub")],
            unknown_signer: false,
            salvage: false,
            newest: None,
        }
    }

    fn verify(&self, name: &str) -> Verify {
        Verify {
            backup: self.at(name),
            signers: vec![self.at("server.pub")],
            newest: None,
            recipients: Vec::new(),
        }
    }

    /// The names in the world's directory that begin with `name`.
    fn named(&self, name: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.dir.path())
            .expect("a directory")
            .map(|e| {
                e.expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|n| n.starts_with(name))
            .collect();
        names.sort();
        names
    }
}

fn run_with(config: &Config, command: &Command) -> Result<Vec<Value>, CommandError> {
    let mut out = Vec::new();
    run(config, command, &mut out)?;
    Ok(String::from_utf8(out)
        .expect("text")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a JSON line"))
        .collect())
}

/// The whole way, by either custodian: sealed, verified, restored without
/// the master key, and checked with nothing but the root key.
#[test]
fn a_sealed_backup_is_restored_by_either_custodian_and_checks_whole() {
    let world = World::new();
    world.tenant("globex");
    let said = world.seal("backup");
    assert_eq!(said["contents"]["tenants"], 2, "both tenants");
    assert_eq!(said["contents"]["versions"], 2, "both vCons");
    sealed::verify(&world.verify("backup"), &mut Vec::new()).expect("verifies");
    for key in ["a", "b"] {
        let to = world.at(&format!("by-{key}"));
        let request = Restore {
            to: Some(to.clone()),
            ..world.restore("backup", key)
        };
        sealed::restore(&request, &mut Vec::new()).expect("restores");
        let config = world.config.clone().for_restored(to);
        let checked = run_with(&config, &Command::Check).expect("checks whole");
        let last = checked.last().expect("a summary");
        assert_eq!(
            (&last["tenants"], &last["problems"]),
            (&json!(2), &json!(0)),
            "restored with {key}"
        );
    }
}

/// M4: the catalogs, which the master key opens, are never beside the
/// backup, and are gone from the data directory when it ends.
#[test]
fn nothing_that_the_master_key_opens_is_left_anywhere() {
    let world = World::new();
    world.seal("backup");
    assert_eq!(
        world.named("backup"),
        ["backup", "backup-journal.jsonl", "backup.receipt"],
        "beside the backup"
    );
    assert!(
        !world.config.data_dir.join(SCRATCH).exists(),
        "in the data directory"
    );
    // A run that was killed left some; the next one removes it.
    let left = world.config.data_dir.join(SCRATCH).join("tenants/t");
    std::fs::create_dir_all(&left).expect("left");
    world.seal("second");
    assert!(
        !world.config.data_dir.join(SCRATCH).exists(),
        "nor what a killed run left"
    );
}

/// H2: a restore from an older backup does not make the next one look old.
#[test]
fn after_a_restore_the_next_backup_is_still_the_newest() {
    let world = World::new();
    for name in ["one", "two", "three"] {
        world.seal(name);
    }
    sealed::restore(&world.restore("two", "a"), &mut Vec::new()).expect("restores");
    let mut config = world.config.clone();
    config.data_dir = world.at("two-restored");
    let to = world.at("after");
    let said = run_with(
        &config,
        &Command::SealBackup {
            to: to.clone(),
            how: world.how(),
        },
    )
    .expect("sealed by the restored server");
    assert_eq!(
        (&said[0]["number"], &said[0]["history"]),
        (&json!(4), &json!("log-behind")),
        "it goes on after number 3, and says why"
    );
    let request = Verify {
        newest: Some(world.at("three.receipt")),
        ..world.verify("after")
    };
    sealed::verify(&request, &mut Vec::new()).expect("newer than the newest receipt");
    let request = Verify {
        newest: Some(world.at("three.receipt")),
        ..world.verify("one")
    };
    assert!(
        matches!(
            sealed::verify(&request, &mut Vec::new()),
            Err(SealedError::Standing(Standing::Older))
        ),
        "T6: the first in its place is refused"
    );
}

#[test]
fn a_plain_backup_is_refused_when_sealing_is_required() {
    let mut world = World::new();
    world.config.backup.require_sealed = true;
    let error = world
        .run(&Command::Backup {
            to: world.at("plain"),
        })
        .expect_err("refused");
    assert!(
        matches!(&error, CommandError::NotSealed(e) if matches!(**e, NotSealed::PlainRefused)),
        "{error}"
    );
    assert!(world.named("plain").is_empty(), "nothing is written");
    world.seal("backup");
}

#[test]
fn a_backup_seals_when_something_names_a_recipient() {
    let world = World::new();
    let none = Sealing::default();
    let flags = world.how();
    let receipt = Sealing {
        receipt: Some(world.at("receipt")),
        ..Sealing::default()
    };
    let mut configured = world.config.clone();
    configured.backup.recipients = vec![crate::config::Recipient {
        file: world.at("a.pub"),
        id: Hex([0; 48]),
    }];
    for (config, how, plain, sealed) in [
        (&world.config, &none, false, false),
        (&world.config, &flags, false, true),
        (&configured, &none, false, true),
        (&configured, &none, true, false),
        // Without a recipient it is refused, and no plain copy is made.
        (&world.config, &receipt, false, true),
    ] {
        assert_eq!(seals(config, how, plain), sealed, "plain asked: {plain}");
    }
}

/// Everything that can be known to fail does so before a number is taken
/// or a file made.
#[test]
fn a_backup_that_cannot_be_sealed_is_refused_first() {
    let mut world = World::new();
    world.config.backup.recipients = vec![
        crate::config::Recipient {
            file: world.at("a.pub"),
            id: Hex([0; 48]),
        },
        crate::config::Recipient {
            file: world.at("b.pub"),
            id: Hex([1; 48]),
        },
    ];
    let how = world.how();
    let one = vec![world.at("a.pub")];
    type Case<'c> = (&'c str, Sealing, fn(&NotSealed) -> bool);
    let cases: [Case<'_>; 5] = [
        (
            "one recipient",
            Sealing {
                seal_to: one.clone(),
                ..how.clone()
            },
            |e| matches!(e, NotSealed::OneRecipient),
        ),
        (
            "the same twice",
            Sealing {
                seal_to: [one.clone(), one].concat(),
                ..how.clone()
            },
            |e| matches!(e, NotSealed::SameRecipient(_)),
        ),
        (
            "M6: a file whose key is not the configured one",
            Sealing {
                seal_to: Vec::new(),
                ..how.clone()
            },
            |e| matches!(e, NotSealed::AnotherKey(..)),
        ),
        (
            "no signing key",
            Sealing {
                signing_key: None,
                ..how.clone()
            },
            |e| matches!(e, NotSealed::NoSigningKey),
        ),
        (
            "a public key where the signing key goes",
            Sealing {
                signing_key: Some(world.at("server.pub")),
                ..how
            },
            |e| matches!(e, NotSealed::KeyFile(..)),
        ),
    ];
    for (case, how, right) in cases {
        let to = world.at("backup-refused");
        let error = world.run(&Command::SealBackup { to, how }).expect_err(case);
        assert!(
            matches!(&error, CommandError::NotSealed(e) if right(e)),
            "{case}: {error}"
        );
        assert!(
            world.named("backup").is_empty(),
            "{case}: no file and no journal"
        );
    }
}

#[test]
fn a_backup_takes_the_place_of_nothing() {
    let world = World::new();
    std::fs::write(world.at("backup"), "someone's file").expect("written");
    let error = world
        .run(&Command::SealBackup {
            to: world.at("backup"),
            how: world.how(),
        })
        .expect_err("refused");
    assert!(
        matches!(&error, CommandError::NotSealed(e) if matches!(**e, NotSealed::Exists(_))),
        "{error}"
    );
    assert_eq!(
        std::fs::read(world.at("backup")).expect("there"),
        b"someone's file",
        "it is as it was"
    );
}

#[test]
fn a_directory_gets_a_file_named_for_its_time_and_number() {
    let world = World::new();
    let to = world.at("store");
    std::fs::create_dir(&to).expect("made");
    for number in [1, 2] {
        let said = world
            .run(&Command::SealBackup {
                to: to.clone(),
                how: world.how(),
            })
            .expect("sealed");
        let path = said[0]["to"].as_str().expect("where it is");
        assert!(
            path.ends_with(&format!("Z-{number}.sealed")) && Path::new(path).is_file(),
            "{path}"
        );
    }
}

/// `backup seal`, for what the database's own tools made.
#[test]
fn files_of_other_programs_are_sealed_and_restored_as_they_were() {
    let world = World::new();
    let old = world.at("old-backup");
    std::fs::create_dir_all(old.join("tenants/a1")).expect("made");
    std::fs::write(old.join("server.sqlite"), "registry").expect("written");
    std::fs::write(old.join("tenants/a1/catalog.sqlite"), "catalog").expect("written");
    std::fs::write(world.at("dump.sql"), "dump").expect("written");
    world
        .run(&Command::SealFiles {
            to: world.at("files"),
            how: world.how(),
            source: Source::Files(vec![world.at("dump.sql"), old]),
        })
        .expect("sealed");
    let mut out = Vec::new();
    sealed::restore(&world.restore("files", "a"), &mut out).expect("restores");
    let said: Value = serde_json::from_slice(&out).expect("JSON");
    assert_eq!(
        said["checks"]["contents_examined"], "not checked",
        "nothing is claimed of what is in them"
    );
    let to = world.at("files-restored");
    for (name, content) in [
        ("dump.sql", "dump"),
        ("old-backup/server.sqlite", "registry"),
        ("old-backup/tenants/a1/catalog.sqlite", "catalog"),
    ] {
        assert_eq!(
            std::fs::read_to_string(to.join(name)).expect("restored"),
            content,
            "{name}"
        );
    }
}

/// M5: a program that dies half way ends its output as one that is done
/// does.
#[test]
fn what_a_program_that_failed_wrote_is_not_sealed() {
    let world = World::new();
    let program = |script: &str| {
        let words = ["sh", "-c", script].map(str::to_owned).to_vec();
        world.run(&Command::SealFiles {
            to: world.at("dump"),
            how: world.how(),
            source: Source::Program("dump.sql".to_owned(), words),
        })
    };
    let error = program("echo half; exit 3").expect_err("refused");
    assert!(
        matches!(&error, CommandError::NotSealed(e) if matches!(**e, NotSealed::Program(..))),
        "{error}"
    );
    assert!(world.named("dump").is_empty(), "nothing is left");
    program("echo whole").expect("sealed");
    let mut out = Vec::new();
    sealed::restore(&world.restore("dump", "a"), &mut out).expect("restores");
    let said: Value = serde_json::from_slice(&out).expect("JSON");
    assert_eq!(
        said["checks"]["source_read_to_its_end"], "proven",
        "the program ended with 0"
    );
}

#[test]
fn names_a_backup_cannot_hold_are_refused_before_a_byte_is_written() {
    let world = World::new();
    let refused = |source: PathBuf| {
        let error = world
            .run(&Command::SealFiles {
                to: world.at("files"),
                how: world.how(),
                source: Source::Files(vec![source]),
            })
            .expect_err("refused");
        assert!(world.named("files").is_empty(), "nothing is written");
        assert!(
            world.named("backup-journal").is_empty(),
            "and no number is taken"
        );
        error.to_string()
    };
    let spaced = world.at("a file");
    std::fs::write(&spaced, "x").expect("written");
    let said = refused(spaced.clone());
    assert!(
        said.starts_with(&format!("{}: a name in a backup", spaced.display())),
        "a space, and which file: {said}"
    );
    let linked = world.at("dir");
    std::fs::create_dir(&linked).expect("made");
    std::os::unix::fs::symlink("/etc/passwd", linked.join("link")).expect("linked");
    assert!(refused(linked).contains("no links"), "a link");
}

/// H3: a rotation names the backups that would never open again, changes
/// nothing until that is accepted, and lets the rest of the keys go on.
#[test]
fn a_rotation_lists_the_backups_that_need_the_old_root() {
    let mut world = World::new();
    world.config.backup.signing_key = Some(world.at("server"));
    world.seal("one");
    let new = world.at("new.key");
    std::fs::write(&new, [0xa5; 32]).expect("the new key");
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    let rekey = |acknowledge_backups| Command::RekeyMaster {
        new_master: Some(new.clone()),
        to_backend: None,
        acknowledge_backups,
    };
    let error = world.run(&rekey(false)).expect_err("refused");
    assert!(matches!(error, CommandError::NeedOldRoot(1)), "{error}");
    world
        .run(&Command::Check)
        .expect("the old key is still the key");
    let said = world.run(&rekey(true)).expect("rotates");
    assert_eq!(
        said[0]["backup_needs_the_old_root"], 1,
        "the backup is named"
    );
    // The next backup needs the new key, and its rotation lists only it.
    world.config.master_key = Some(new);
    world.seal("two");
    let mut out = Vec::new();
    let now = root_named(&OpensWith::MasterKey(
        crate::envelope::Key::load_master(&world.at("new.key"))
            .expect("the key")
            .id(),
    ));
    assert!(
        matches!(
            needing_old_root(&world.config, &now, false, &mut out),
            Err(CommandError::NeedOldRoot(1))
        ),
        "one under the new key"
    );
}

/// H5: a configuration that names a bucket or a database reads neither for
/// a restored directory.
#[test]
fn a_restored_directory_is_checked_with_its_own_objects() {
    let world = World::new();
    world.seal("backup");
    sealed::restore(&world.restore("backup", "a"), &mut Vec::new()).expect("restores");
    let to = world.at("backup-restored");
    let mut config = crate::config::parse(&format!(
        "listen = \"127.0.0.1:1\"\ndata_dir = {:?}\nmaster_key = {:?}\n\
         [tls]\ncert = \"c\"\nkey = \"k\"\n\
         [storage]\nobjects = \"s3\"\n[storage.s3]\nendpoint = \"http://127.0.0.1:1\"\n\
         region = \"r\"\nbucket = \"live\"\nallow_http = true\n",
        world.config.data_dir,
        world.at("master.key"),
    ))
    .expect("a configuration with a bucket no one answers for");
    config = config.for_restored(to.clone());
    run_with(&config, &Command::Check).expect("reads no bucket");
    // One object lost: it is missed, though the live directory has it.
    let objects = walk(&to)
        .into_iter()
        .find(|p| p.to_string_lossy().contains("/objects/"))
        .expect("an object");
    std::fs::remove_file(objects).expect("removed");
    assert!(
        matches!(
            run_with(&config, &Command::Check),
            Err(CommandError::CheckFound(1))
        ),
        "the live data does not stand in"
    );
}

fn walk(directory: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut open = vec![directory.to_owned()];
    while let Some(at) = open.pop() {
        for entry in std::fs::read_dir(at).expect("a directory") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                open.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

/// Two backups at a time would share the scratch directory and the numbers.
#[test]
fn a_second_backup_at_the_same_time_is_refused() {
    let world = World::new();
    let held = Journal::open(&Journal::beside(&world.at("server"))).expect("held");
    let error = world
        .run(&Command::SealBackup {
            to: world.at("backup"),
            how: world.how(),
        })
        .expect_err("refused");
    assert!(
        error.to_string().contains("another sealed backup"),
        "{error}"
    );
    drop(held);
    world.seal("backup");
}

#[test]
fn a_run_that_fails_leaves_no_file_and_its_number_is_not_used_again() {
    let world = World::new();
    world.seal("one");
    // A source that is not there is found before a number is taken.
    let error = world
        .run(&Command::SealFiles {
            to: world.at("two"),
            how: world.how(),
            source: Source::Files(vec![PathBuf::from("/nonexistent/file")]),
        })
        .expect_err("refused");
    assert!(error.to_string().contains("/nonexistent/file"), "{error}");
    let words = ["false"].map(str::to_owned).to_vec();
    world
        .run(&Command::SealFiles {
            to: world.at("two"),
            how: world.how(),
            source: Source::Program("x".to_owned(), words),
        })
        .expect_err("the program fails");
    assert!(world.named("two").is_empty(), "nothing is left");
    let said = world.seal("three");
    assert_eq!(
        (&said["number"], &said["history"]),
        (&json!(3), &json!("continues")),
        "number 2 was used up by the run that failed"
    );
}

/// The backup has its name and is in the journal: whatever fails then, it is
/// recorded as made and its report, which holds the receipt, is printed.
#[test]
fn a_backup_whose_receipt_cannot_be_written_is_made_all_the_same() {
    let world = World::new();
    let mut out = Vec::new();
    let error = run(
        &world.config,
        &Command::SealBackup {
            to: world.at("one"),
            how: Sealing {
                receipt: Some(world.at("missing/receipt")),
                ..world.how()
            },
        },
        &mut out,
    )
    .expect_err("the receipt is not there");
    assert!(
        matches!(&error, CommandError::NotSealed(e) if matches!(**e, NotSealed::Receipt(..))),
        "{error}"
    );
    let said: Value = serde_json::from_slice(&out).expect("the report");
    assert_eq!(said["made"], true, "and says so");
    sealed::verify(&world.verify("one"), &mut Vec::new()).expect("verifies");
    assert_eq!(
        world.seal("two")["history"],
        "continues",
        "the admin log has the first"
    );
}

/// Its directory can be written and not read, so that it cannot be opened
/// to sync it.
#[test]
fn a_backup_whose_directory_cannot_be_synced_is_made_all_the_same() {
    let world = World::new();
    let store = world.at("store");
    std::fs::create_dir(&store).expect("made");
    let mode = |mode| {
        std::fs::set_permissions(&store, std::fs::Permissions::from_mode(mode)).expect("chmod");
    };
    mode(0o300);
    let done = world.run(&Command::SealBackup {
        to: store.join("one"),
        how: world.how(),
    });
    mode(0o700);
    // SAFETY: geteuid takes nothing and cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        done.expect("root reads any directory");
    } else {
        assert!(
            matches!(&done, Err(CommandError::NotSealed(e)) if matches!(**e, NotSealed::NotSynced(..))),
            "{done:?}"
        );
    }
    sealed::verify(&world.verify("store/one"), &mut Vec::new()).expect("verifies");
    assert_eq!(
        world.seal("two")["history"],
        "continues",
        "the admin log has the first"
    );
}

/// The newest receipt is what shows an older backup: it is never half
/// written over.
#[test]
fn a_receipt_is_replaced_by_the_whole_next_one() {
    let world = World::new();
    let how = Sealing {
        receipt: Some(world.at("newest")),
        ..world.how()
    };
    let seal = |name: &str| {
        let to = world.at(name);
        let how = how.clone();
        world
            .run(&Command::SealBackup { to, how })
            .expect("sealed")
            .remove(0)
    };
    let read = |name: &str| -> Value {
        serde_json::from_slice(&std::fs::read(world.at(name)).expect("there")).expect("JSON")
    };
    let one = seal("one");
    // Another name for the first file: written over, it would change too.
    std::fs::hard_link(world.at("newest"), world.at("first")).expect("linked");
    let two = seal("two");
    assert_eq!(read("newest"), two["receipt"], "the newest");
    assert_eq!(read("first"), one["receipt"], "the first is as it was");
    assert_eq!(
        world.named("newest"),
        ["newest"],
        "nothing is left beside it"
    );
}

/// An old plain backup that `backup seal` sealed needs the old root key, and
/// nothing in its statement says so.
#[test]
fn a_rotation_counts_the_backups_of_files() {
    let mut world = World::new();
    world.config.backup.signing_key = Some(world.at("server"));
    std::fs::write(world.at("old"), "a plain backup").expect("written");
    world
        .run(&Command::SealFiles {
            to: world.at("files"),
            how: world.how(),
            source: Source::Files(vec![world.at("old")]),
        })
        .expect("sealed");
    let root = root_named(&OpensWith::MasterKey(
        crate::envelope::Key::load_master(&world.at("master.key"))
            .expect("the key")
            .id(),
    ));
    let mut out = Vec::new();
    let refused = needing_old_root(&world.config, &root, false, &mut out);
    assert!(
        matches!(refused, Err(CommandError::NeedOldRoot(1))),
        "{refused:?}"
    );
    let said: Value = serde_json::from_slice(&out).expect("a line");
    assert_eq!(said["root"], "not known", "and says what it cannot say");
}

/// The scratch directory is on the server's own disk: it is not filled.
#[test]
fn a_backup_whose_catalogs_have_no_room_is_refused_before_a_copy() {
    let world = World::new();
    let catalog = walk(&world.config.data_dir)
        .into_iter()
        .find(|p| p.ends_with("catalog.sqlite"))
        .expect("a catalog");
    // Eight TiB that take no room.
    std::fs::File::options()
        .write(true)
        .open(catalog)
        .and_then(|file| file.set_len(8 << 40))
        .expect("longer");
    let error = world
        .run(&Command::SealBackup {
            to: world.at("backup"),
            how: world.how(),
        })
        .expect_err("refused");
    assert!(
        matches!(&error, CommandError::NotSealed(e) if matches!(**e, NotSealed::NoRoom { .. })),
        "{error}"
    );
    assert_eq!(
        world.named("backup"),
        ["backup-journal.jsonl"],
        "no backup, and no part of one"
    );
}

/// A rename over a device or a pipe would put a file in its place.
#[test]
fn a_receipt_takes_the_place_of_a_regular_file_only() {
    use std::os::unix::fs::FileTypeExt as _;
    let world = World::new();
    let socket = world.at("socket");
    let _bound = std::os::unix::net::UnixListener::bind(&socket).expect("bound");
    let done = world.run(&Command::SealBackup {
        to: world.at("one"),
        how: Sealing {
            receipt: Some(socket.clone()),
            ..world.how()
        },
    });
    assert!(
        matches!(&done, Err(CommandError::NotSealed(e)) if matches!(**e, NotSealed::Receipt(..))),
        "{done:?}"
    );
    let there = socket.symlink_metadata().expect("still there");
    assert!(there.file_type().is_socket(), "it is what it was");
    sealed::verify(&world.verify("one"), &mut Vec::new()).expect("the backup is made");
}
