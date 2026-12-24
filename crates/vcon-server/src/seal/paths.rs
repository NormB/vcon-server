// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The rules for the names in a sealed backup, in one place: a rehearsal,
//! which writes nothing, refuses exactly what a restore refuses.
//!
//! The files of one tenant (`tenants/<id>/…`) form one group, and the files
//! outside every tenant come in ascending order. That bounds the memory: a
//! 16-byte hash of each file's name is kept for the open group, one entry
//! for each tenant, and one path.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;

use super::digest::Sha384;

/// The most bytes a path holds.
pub const PATH_MAX: usize = 512;
/// The most bytes one part of it holds, as common filesystems allow.
pub const PART_MAX: usize = 255;

/// Whether a backup may hold a file at `path`: relative, at most
/// [`PATH_MAX`] bytes, each part of 1 to [`PART_MAX`] ASCII letters, digits,
/// `.`, `_` and `-`, and none of them `.` or `..`.
#[must_use]
pub fn is_path(path: &str) -> bool {
    path.len() <= PATH_MAX
        && path.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && part.len() <= PART_MAX
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}

/// The tenant's directory `path` is in, if it is in one.
fn tenant_of(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("tenants/")?;
    let end = rest.find('/')?;
    Some(&path[.."tenants/".len() + end])
}

/// Which rule a name breaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Broken {
    /// Not a path a backup may hold ([`is_path`]).
    NotAPath,
    /// The file was sent before.
    Twice(String),
    /// It is a file here and a directory elsewhere.
    FileAndDirectory(String),
    /// A file of a tenant whose group ended, or that was dropped.
    TenantEnded(String),
    /// A file outside every tenant, after one that sorts behind it.
    Order(String),
    /// Dropped, but not sent, dropped before, or not one of the open group.
    NotSent(String),
    /// A tenant's file after the registry in a data directory's backup.
    TenantAfterRegistry,
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Broken::NotAPath => f.write_str("the backup names a file outside its own directory"),
            Broken::Twice(path) => write!(f, "the backup holds {path} twice"),
            Broken::FileAndDirectory(path) => {
                write!(f, "the backup holds {path} as a file and as a directory")
            }
            Broken::TenantEnded(path) => {
                write!(
                    f,
                    "{path} in the backup is not with its tenant's other files"
                )
            }
            Broken::Order(path) => write!(f, "{path} in the backup is out of order"),
            Broken::TenantAfterRegistry => {
                f.write_str("the backup holds a tenant after the registry that lists the tenants")
            }
            Broken::NotSent(path) => {
                write!(f, "the backup takes back {path}, which it does not hold")
            }
        }
    }
}

type Short = [u8; 16];

fn short(path: &str) -> Short {
    let mut out = [0; 16];
    out.copy_from_slice(&Sha384::of(path.as_bytes()).0[..16]);
    out
}

/// The open group: one tenant's files and directories.
#[derive(Debug)]
struct Group {
    tenant: String,
    files: HashSet<Short>,
    dropped: BTreeSet<Short>,
    directories: BTreeSet<String>,
}

impl Group {
    fn file(&mut self, path: &str) -> Result<(), Broken> {
        for (end, _) in path.match_indices('/') {
            let directory = &path[..end];
            if self.directories.contains(directory) {
                continue;
            }
            if self.files.contains(&short(directory)) {
                return Err(Broken::FileAndDirectory(directory.to_owned()));
            }
            self.directories.insert(directory.to_owned());
        }
        if self.directories.contains(path) {
            return Err(Broken::FileAndDirectory(path.to_owned()));
        }
        if !self.files.insert(short(path)) {
            return Err(Broken::Twice(path.to_owned()));
        }
        Ok(())
    }
}

/// The names seen so far, each held to the rules as it comes.
#[derive(Debug, Default)]
pub struct Paths {
    group: Option<Group>,
    /// Every tenant's directory seen, and whether it was dropped.
    tenants: BTreeMap<String, bool>,
    /// The file outside every tenant that came last, after those before it
    /// whose names it begins with: between `a` and `a/b` only names that
    /// begin with `a` can come, so a file that is a directory of a later
    /// one is still here.
    outside: Vec<String>,
    tenant_after_outside: bool,
}

impl Paths {
    /// Takes the file `path`.
    ///
    /// # Errors
    ///
    /// The rule it breaks.
    pub fn file(&mut self, path: &str) -> Result<(), Broken> {
        if !is_path(path) {
            return Err(Broken::NotAPath);
        }
        let Some(tenant) = tenant_of(path) else {
            return self.outside(path);
        };
        if self.group.as_ref().is_none_or(|open| open.tenant != tenant) {
            if self.tenants.contains_key(tenant) {
                return Err(Broken::TenantEnded(path.to_owned()));
            }
            self.tenants.insert(tenant.to_owned(), false);
            self.tenant_after_outside |= !self.outside.is_empty();
        }
        let open = match self.group.take() {
            Some(open) if open.tenant == tenant => open,
            _ => Group {
                tenant: tenant.to_owned(),
                files: HashSet::new(),
                dropped: BTreeSet::new(),
                directories: BTreeSet::new(),
            },
        };
        self.group.insert(open).file(path)
    }

    fn outside(&mut self, path: &str) -> Result<(), Broken> {
        // `tenants` and what is directly in it are directories.
        if path == "tenants" || path.starts_with("tenants/") {
            return Err(Broken::FileAndDirectory(path.to_owned()));
        }
        match self.outside.last() {
            Some(last) if last == path => return Err(Broken::Twice(path.to_owned())),
            Some(last) if last.as_str() > path => return Err(Broken::Order(path.to_owned())),
            _ => {}
        }
        while self
            .outside
            .pop_if(|before| !path.starts_with(&**before))
            .is_some()
        {}
        let directory = |file: &&String| path.as_bytes()[file.len()] == b'/';
        if let Some(file) = self.outside.iter().find(directory) {
            return Err(Broken::FileAndDirectory(file.clone()));
        }
        self.group = None;
        self.outside.push(path.to_owned());
        Ok(())
    }

    /// Takes back the file `path` of the open group.
    ///
    /// # Errors
    ///
    /// The rule it breaks.
    pub fn dropped_file(&mut self, path: &str) -> Result<(), Broken> {
        if !is_path(path) {
            return Err(Broken::NotAPath);
        }
        let name = short(path);
        let sent = self
            .group
            .as_mut()
            .is_some_and(|open| open.files.contains(&name) && open.dropped.insert(name));
        if sent {
            Ok(())
        } else {
            Err(Broken::NotSent(path.to_owned()))
        }
    }

    /// Takes back every file of the tenant whose directory is `path`.
    ///
    /// # Errors
    ///
    /// The rule it breaks.
    pub fn dropped_tenant(&mut self, path: &str) -> Result<(), Broken> {
        if !is_path(path) {
            return Err(Broken::NotAPath);
        }
        match self.tenants.get_mut(path) {
            Some(dropped) if !*dropped => {
                *dropped = true;
                self.group.take_if(|open| open.tenant == path);
                Ok(())
            }
            _ => Err(Broken::NotSent(path.to_owned())),
        }
    }

    /// Holds the whole to the rule for a data directory: the registry comes
    /// after every tenant, so that it lists no tenant the backup lacks.
    ///
    /// # Errors
    ///
    /// [`Broken::TenantAfterRegistry`].
    pub fn is_data_directory(&self) -> Result<(), Broken> {
        if self.tenant_after_outside {
            Err(Broken::TenantAfterRegistry)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_relative_paths_are_taken() {
        let part = "a".repeat(PART_MAX);
        let longest = format!("{part}/{part}/a");
        assert!(longest.len() == PATH_MAX + 1, "one byte too long");
        let longest = &longest[1..];
        for good in [
            "a",
            "server.sqlite",
            "tenants/0a/objects/ff/1",
            ".x",
            &part,
            longest,
        ] {
            assert!(is_path(good), "{good} is taken");
        }
        let long_part = "a".repeat(PART_MAX + 1);
        let too_long = format!("a{longest}");
        for bad in [
            "",
            "/",
            "/etc/passwd",
            "a/",
            "a//b",
            ".",
            "..",
            "../a",
            "a/../b",
            "a/./b",
            "a b",
            "a\\b",
            "a\0",
            "a\n",
            "\u{e9}",
            "~",
            &long_part,
            &too_long,
        ] {
            assert!(!is_path(bad), "{bad:?} is refused");
            let mut paths = Paths::default();
            assert_eq!(paths.file(bad), Err(Broken::NotAPath), "{bad:?}, sent");
            assert_eq!(
                paths.dropped_file(bad),
                Err(Broken::NotAPath),
                "{bad:?}, dropped"
            );
        }
    }

    /// The names of a backup, `-` before one that is taken back and `=`
    /// before a tenant's directory that is: the first refusal, if any.
    fn first_refusal(names: &[&str]) -> Option<Broken> {
        let mut paths = Paths::default();
        names.iter().find_map(|name| {
            match (name.strip_prefix('-'), name.strip_prefix('=')) {
                (Some(file), _) => paths.dropped_file(file),
                (_, Some(tenant)) => paths.dropped_tenant(tenant),
                _ => paths.file(name),
            }
            .err()
        })
    }

    #[test]
    fn the_names_of_a_data_directory_are_taken() {
        assert_eq!(
            first_refusal(&[
                "tenants/a1/objects/0f/01",
                "tenants/a1/objects/0f/02",
                "-tenants/a1/objects/0f/01",
                "tenants/a1/catalog.sqlite",
                "tenants/b2/catalog.sqlite",
                "=tenants/a1",
                "registry.key",
                "server.sqlite",
            ]),
            None,
            "objects, catalogs, one object and one tenant gone, the registry"
        );
    }

    #[test]
    fn a_name_that_breaks_a_rule_is_refused_naming_it() {
        let twice = |p: &str| Some(Broken::Twice(p.to_owned()));
        let both = |p: &str| Some(Broken::FileAndDirectory(p.to_owned()));
        let order = |p: &str| Some(Broken::Order(p.to_owned()));
        let ended = |p: &str| Some(Broken::TenantEnded(p.to_owned()));
        let not_sent = |p: &str| Some(Broken::NotSent(p.to_owned()));
        for (names, refusal) in [
            (&["a", "a"][..], twice("a")),
            (&["tenants/a/x", "tenants/a/x"], twice("tenants/a/x")),
            (
                &["tenants/a/x", "-tenants/a/x", "tenants/a/x"],
                twice("tenants/a/x"),
            ),
            (&["b", "a"], order("a")),
            (&["a/b", "a"], order("a")),
            (&["a", "a/b"], both("a")),
            (&["a", "a-b", "a/b"], both("a")),
            (&["a", "a-b", "a-b-c", "a-c", "a/b"], both("a")),
            (&["tenants/a/x", "tenants/a/x/y"], both("tenants/a/x")),
            (&["tenants/a/x/y", "tenants/a/x"], both("tenants/a/x")),
            (&["tenants/a"], both("tenants/a")),
            (&["tenants"], both("tenants")),
            (
                &["tenants/a/x", "tenants/b/x", "tenants/a/y"],
                ended("tenants/a/y"),
            ),
            (&["tenants/a/x", "b", "tenants/a/y"], ended("tenants/a/y")),
            (
                &["tenants/a/x", "=tenants/a", "tenants/a/y"],
                ended("tenants/a/y"),
            ),
            (&["-a"], not_sent("a")),
            (&["a", "-a"], not_sent("a")),
            (
                &["tenants/a/x", "-tenants/a/x", "-tenants/a/x"],
                not_sent("tenants/a/x"),
            ),
            (&["tenants/a/x", "-tenants/a/y"], not_sent("tenants/a/y")),
            (
                &["tenants/a/x", "tenants/b/x", "-tenants/a/x"],
                not_sent("tenants/a/x"),
            ),
            (&["=tenants/a"], not_sent("tenants/a")),
            (
                &["tenants/a/x", "=tenants/a", "=tenants/a"],
                not_sent("tenants/a"),
            ),
            (&["tenants/a/x", "=tenants"], not_sent("tenants")),
            (&["tenants/a/x", "=tenants/a/x"], not_sent("tenants/a/x")),
        ] {
            assert_eq!(first_refusal(names), refusal, "{names:?}");
        }
    }

    /// Names that only begin alike are no one's directory, and files sorted
    /// as plain bytes keep each tenant together.
    #[test]
    fn names_that_begin_alike_are_taken() {
        assert_eq!(
            first_refusal(&["a", "a-b", "a-b-c", "ab", "ab-c"]),
            None,
            "none is a directory"
        );
        let mut names = [
            "server.sqlite",
            "tenants/a/x",
            "tenants/a-b/x",
            "tenants/a/y",
        ];
        names.sort_unstable();
        assert_eq!(first_refusal(&names), None, "a sorted directory: {names:?}");
    }

    #[test]
    fn a_data_directory_ends_with_its_registry() {
        for (names, whole) in [
            (&["tenants/a/x", "registry.key", "server.sqlite"][..], true),
            (&["server.sqlite"], true),
            (&["registry.key", "tenants/a/x", "server.sqlite"], false),
        ] {
            let mut paths = Paths::default();
            for name in names {
                paths.file(name).expect("taken");
            }
            assert_eq!(paths.is_data_directory().is_ok(), whole, "{names:?}");
        }
    }
}
