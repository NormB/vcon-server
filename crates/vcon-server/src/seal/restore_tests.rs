// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Tests of opening a backup: what is reported whole is whole, and on any
//! fault no directory has the name asked for.

use std::os::unix::fs::PermissionsExt as _;
use std::sync::LazyLock;

use time::macros::datetime;

use super::{
    Header, Hex, Kind, Manifest, NewDirectory, Nowhere, OpenError, Opened, Path, RestoreError,
    SealKey, Signers, Sink, Statement, Verifier, io, open,
};
use crate::seal::crypto::{self, Signer};
use crate::seal::manifest::{
    DataDirectory, History, MANIFEST_FORMAT, Place, Root, STATEMENT_FORMAT, SourceEnd,
};
use crate::seal::records::{Totals, Writer};
use crate::seal::stream::{Sealer, sign};

struct Keys {
    custodian: SealKey,
    server: Signer,
}

static KEYS: LazyLock<Keys> = LazyLock::new(|| Keys {
    custodian: SealKey::generate().expect("a seal key"),
    server: Signer::new(&crypto::signing_private().expect("a seed")).expect("a signing key"),
});

pub(crate) fn signers() -> Vec<Verifier> {
    vec![Verifier::new(&KEYS.server.public)]
}

/// One record to send.
enum Send<'r> {
    File(&'r str, &'r [u8]),
    Drop(&'r str),
    DropTenant(&'r str),
}
use Send::{Drop as Back, DropTenant, File as Put};

/// A data directory: a tenant with an object purged meanwhile, a tenant
/// removed meanwhile, and the registry.
const WHOLE: &[Send<'_>] = &[
    Put("tenants/a1/objects/0f/01", b"kept"),
    Put("tenants/a1/objects/0f/02", b"purged"),
    Back("tenants/a1/objects/0f/02"),
    Put("tenants/a1/catalog.sqlite", b"catalog"),
    Put("tenants/b2/catalog.sqlite", b"removed"),
    DropTenant("tenants/b2"),
    Put("registry.key", b"root"),
    Put("server.sqlite", b"registry"),
];

/// Seals `records`; `change` may spoil the manifest.
fn sealed(records: &[Send<'_>], change: impl FnOnce(&mut Manifest)) -> Vec<u8> {
    let named = (Hex(crypto::random()), Hex([7; 16]), 1);
    let place = Place {
        backup: named.0,
        series: named.1,
        number: named.2,
        signer: signers()[0].id,
        previous: None,
        claimed_at: datetime!(2027-01-01 00:00 UTC),
    };
    let to = [KEYS.custodian.public.clone()];
    let header = Header::make(named, &to, &KEYS.server).expect("a header");
    let recipients = header.0.recipients.clone();
    let mut writer = Writer::new(Sealer::new(Vec::new(), header).expect("begun"));
    for record in records {
        match record {
            Put(path, content) => writer.file(path, &mut &content[..]).map(drop),
            Back(path) => writer.dropped_file(path),
            DropTenant(path) => writer.dropped_tenant(path),
        }
        .expect("written");
    }
    let sealer = writer
        .finish(|totals: Totals| {
            let mut manifest = Manifest {
                format: MANIFEST_FORMAT.to_owned(),
                place: place.clone(),
                server_version: "0.7.0".to_owned(),
                kind: Kind::DataDirectory,
                data: Some(DataDirectory {
                    catalog_version: 17,
                    transit_address: None,
                    tenants: 1,
                    versions: 1,
                    objects_from: None,
                }),
                source_end: SourceEnd::Files,
                files: totals.files,
                dropped: totals.dropped,
                bytes: totals.bytes,
                list_sha384: totals.list_sha384,
            };
            change(&mut manifest);
            manifest.to_bytes()
        })
        .expect("written");
    let (sent, unsigned) = sealer.finish().expect("written");
    let statement = Statement {
        format: STATEMENT_FORMAT.to_owned(),
        place,
        history: History::First,
        root: Some(Root {
            backend: "file".to_owned(),
            key: "0123456789abcdef".to_owned(),
            mount: None,
            versions: Vec::new(),
        }),
        recipients,
        chunks: sent.chunks,
        sealed_bytes: sent.bytes,
        sealed_sha384: sent.sha384,
    };
    let receipt = sign(&statement, &KEYS.server).expect("signed");
    unsigned.finish(&receipt).expect("written")
}

pub(crate) fn server() -> &'static Signer {
    &KEYS.server
}

pub(crate) fn key() -> &'static SealKey {
    &KEYS.custodian
}

pub(crate) fn whole() -> Vec<u8> {
    sealed(WHOLE, |_| ())
}

/// A backup of `files`, all outside tenants.
pub(crate) fn sealed_files(files: &[(&str, &[u8])]) -> Vec<u8> {
    let records: Vec<Send<'_>> = files
        .iter()
        .map(|(path, content)| Put(path, content))
        .collect();
    sealed(&records, |_| ())
}

fn restore(bytes: &[u8], to: &Path) -> Result<Opened, RestoreError> {
    let mut directory = NewDirectory::begin(to)?;
    directory.make_sure_of_room(bytes.len() as u64)?;
    let signers = signers();
    let opened = open(
        bytes,
        &KEYS.custodian,
        Signers::Known(&signers),
        &mut directory,
    )?;
    directory.publish()?;
    Ok(opened)
}

/// Files by path, with their content.
type Files = Vec<(String, Vec<u8>)>;

/// Every file under `directory`.
pub(crate) fn files(directory: &Path) -> Files {
    fn walk(root: &Path, at: &Path, found: &mut Files) {
        for entry in std::fs::read_dir(at).expect("a directory") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                let name = path.strip_prefix(root).expect("inside").to_string_lossy();
                found.push((name.into_owned(), std::fs::read(&path).expect("a file")));
            }
        }
    }
    let mut found = Vec::new();
    walk(directory, directory, &mut found);
    found.sort();
    found
}

/// What a directory holds, by name.
fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .expect("a directory")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn a_backup_is_restored_as_it_was_at_its_end() {
    let dir = tempfile::tempdir().expect("dir");
    let to = dir.path().join("restored");
    let opened = restore(&whole(), &to).expect("restores");
    assert_eq!(opened.signer, Some(signers()[0].id), "its signer");
    let kept: Files = [
        ("registry.key", &b"root"[..]),
        ("server.sqlite", b"registry"),
        ("tenants/a1/catalog.sqlite", b"catalog"),
        ("tenants/a1/objects/0f/01", b"kept"),
    ]
    .map(|(name, content)| (name.to_owned(), content.to_vec()))
    .into();
    assert_eq!(files(&to), kept, "without what was purged or removed");
    assert_eq!(names(dir.path()), ["restored"], "nothing else is left");
    for (path, mode) in [
        ("", 0o700),
        ("tenants/a1", 0o700),
        ("tenants/a1/objects/0f/01", 0o600),
    ] {
        let found = std::fs::metadata(to.join(path))
            .expect("restored")
            .permissions()
            .mode();
        assert_eq!(found & 0o777, mode, "{path:?} is its owner's alone");
    }
}

/// T4: at any fault, nothing has the name, and nothing is left beside it.
#[test]
fn a_backup_with_a_fault_leaves_nothing() {
    let dir = tempfile::tempdir().expect("dir");
    let to = dir.path().join("restored");
    let bytes = whole();
    let last = bytes.len() - 1;
    for cut in [100, bytes.len() / 2, last] {
        restore(&bytes[..cut], &to).expect_err("cut short");
        assert!(
            names(dir.path()).is_empty(),
            "cut at {cut}: nothing is left"
        );
    }
    // The last byte of all, after every file was written.
    let mut changed = bytes;
    changed[last] ^= 1;
    restore(&changed, &to).expect_err("changed at its end");
    assert!(names(dir.path()).is_empty(), "nothing is left");
}

#[test]
fn a_manifest_that_does_not_fit_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let to = dir.path().join("restored");
    type Case = (&'static str, fn(&mut Manifest));
    let cases: [Case; 3] = [
        ("another backup's", |m| m.place.backup = Hex([0; 16])),
        ("another count", |m| m.files -= 1),
        ("another kind", |m| {
            m.kind = Kind::Files;
            m.data = None;
        }),
    ];
    for (case, change) in cases {
        let error = restore(&sealed(WHOLE, change), &to).expect_err(case);
        assert!(
            matches!(error, RestoreError::Manifest(_)),
            "{case}: {error}"
        );
        assert!(names(dir.path()).is_empty(), "{case}: nothing is left");
    }
}

/// H1: a registry sent before a tenant may list one the backup lacks.
#[test]
fn a_registry_before_a_tenant_is_refused() {
    let records = [
        Put("server.sqlite", b"registry"),
        Put("tenants/a1/catalog.sqlite", b"catalog"),
    ];
    let signers = signers();
    let error = open(
        &sealed(&records, |_| ())[..],
        &KEYS.custodian,
        Signers::Known(&signers),
        &mut Nowhere,
    )
    .expect_err("refused");
    assert!(matches!(error, RestoreError::Order(_)), "{error}");
}

/// M8: a rehearsal refuses what a restore refuses, by the same rules.
#[test]
fn a_rehearsal_and_a_restore_give_the_same_verdict() {
    let dir = tempfile::tempdir().expect("dir");
    let twice: [Send<'_>; 2] = [Put("a", b"1"), Put("a", b"2")];
    let both = [Put("a", b"1"), Put("a/b", b"2")];
    let outside = [
        Put("tenants/a1/x", b"1"),
        Put("tenants/b2/x", b"1"),
        Back("tenants/a1/x"),
    ];
    for (case, records, good) in [
        ("whole", WHOLE, true),
        ("a file twice", &twice, false),
        ("a file that is a directory", &both, false),
        ("one dropped after its tenant ended", &outside, false),
    ] {
        let bytes = sealed(records, |_| ());
        let signers = signers();
        let rehearsed = open(
            &bytes[..],
            &KEYS.custodian,
            Signers::Known(&signers),
            &mut Nowhere,
        );
        let restored = restore(&bytes, &dir.path().join(case.replace(' ', "-")));
        assert_eq!(rehearsed.is_ok(), good, "{case}, rehearsed");
        assert_eq!(restored.is_ok(), good, "{case}, restored");
    }
}

/// B3: with an unknown signer nothing is said of the origin, and all else
/// is still checked.
#[test]
fn an_unknown_signer_is_taken_only_when_asked_and_not_called_checked() {
    let bytes = whole();
    let error = open(
        &bytes[..],
        &KEYS.custodian,
        Signers::Known(&[]),
        &mut Nowhere,
    )
    .expect_err("no signer is known");
    assert!(
        matches!(error, RestoreError::Open(OpenError::UnknownSigner(_))),
        "{error}"
    );
    let opened =
        open(&bytes[..], &KEYS.custodian, Signers::Unknown, &mut Nowhere).expect("asked for");
    assert_eq!(opened.signer, None, "no signature was checked");
    let mut changed = bytes;
    let at = changed.len() / 2;
    changed[at] ^= 1;
    open(
        &changed[..],
        &KEYS.custodian,
        Signers::Unknown,
        &mut Nowhere,
    )
    .expect_err("a change is refused all the same");
}

#[test]
fn nothing_that_is_there_is_replaced() {
    let dir = tempfile::tempdir().expect("dir");
    let to = dir.path().join("restored");
    std::fs::create_dir(&to).expect("an empty directory");
    assert!(
        matches!(restore(&whole(), &to), Err(RestoreError::Exists(_))),
        "an empty directory is not replaced"
    );
    std::fs::remove_dir(&to).expect("removed");
    std::os::unix::fs::symlink("/nonexistent", &to).expect("a link");
    assert!(
        matches!(restore(&whole(), &to), Err(RestoreError::Exists(_))),
        "nor a link to nothing"
    );
    std::fs::remove_file(&to).expect("removed");
    // Made while the restore ran.
    let directory = NewDirectory::begin(&to).expect("begun");
    std::fs::create_dir(&to).expect("made meanwhile");
    assert!(
        matches!(directory.publish(), Err(RestoreError::Exists(_))),
        "nor one made meanwhile"
    );
    assert_eq!(names(dir.path()), ["restored"], "the partial one is gone");
}

#[test]
fn what_a_killed_restore_left_is_removed_and_a_running_one_is_not() {
    let dir = tempfile::tempdir().expect("dir");
    let to = dir.path().join("restored");
    let left = dir.path().join("restored.partial");
    std::fs::create_dir_all(left.join("tenants/a1")).expect("left");
    std::fs::write(left.join("server.sqlite"), b"half").expect("left");
    restore(&whole(), &to).expect("restores over what was left");
    assert_eq!(names(dir.path()), ["restored"], "and leaves nothing");
    let other = dir.path().join("other");
    let running = NewDirectory::begin(&other).expect("begun");
    assert!(
        matches!(NewDirectory::begin(&other), Err(RestoreError::Busy(_))),
        "a second one to the same name"
    );
    assert!(running.partial().is_dir(), "the first is left alone");
}

/// Someone else's link in the directory being written leads nowhere.
#[test]
fn a_link_in_the_way_is_not_followed() {
    let dir = tempfile::tempdir().expect("dir");
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).expect("made");
    let mut directory = NewDirectory::begin(&dir.path().join("restored")).expect("begun");
    std::os::unix::fs::symlink(&elsewhere, directory.partial().join("tenants")).expect("a link");
    std::os::unix::fs::symlink(
        elsewhere.join("x"),
        directory.partial().join("server.sqlite"),
    )
    .expect("a link");
    assert!(directory.begin("tenants/a1/x").is_err(), "a directory");
    assert!(directory.begin("server.sqlite").is_err(), "a file");
    assert!(names(&elsewhere).is_empty(), "nothing was written there");
}

#[test]
fn a_backup_larger_than_the_free_space_is_refused_at_once() {
    let dir = tempfile::tempdir().expect("dir");
    let directory = NewDirectory::begin(&dir.path().join("restored")).expect("begun");
    let error = directory.make_sure_of_room(u64::MAX).expect_err("no disk");
    assert!(
        matches!(&error, RestoreError::Write(_, e) if e.kind() == io::ErrorKind::StorageFull),
        "{error}"
    );
}

/// Where others may write too, `<name>.partial` can be someone else's: they
/// could change what is restored into it.
#[test]
fn a_partial_directory_of_another_user_is_refused_and_ones_own_is_closed() {
    let dir = tempfile::tempdir().expect("dir");
    let to = dir.path().join("restored");
    let left = dir.path().join("restored.partial");
    std::fs::create_dir(&left).expect("made");
    std::fs::write(left.join("theirs"), b"x").expect("written");
    std::fs::set_permissions(&left, std::fs::Permissions::from_mode(0o777)).expect("chmod");
    // SAFETY: geteuid takes nothing and cannot fail.
    let another = unsafe { libc::geteuid() } + 1;
    let refused = NewDirectory::begin_as(&to, another).map(drop);
    assert!(
        matches!(&refused, Err(RestoreError::NotOurs(path)) if *path == left),
        "{refused:?}"
    );
    assert_eq!(names(&left), ["theirs"], "it is left as it was");
    restore(&whole(), &to).expect("restores over one's own");
    let mode = std::fs::metadata(&to).expect("there").permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "open to its owner alone");
}
