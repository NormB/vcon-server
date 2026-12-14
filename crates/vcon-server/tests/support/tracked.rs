// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The files of the repository, as `git ls-files` names them, for the tests
//! that hold a rule over every tracked file.

use std::path::Path;

/// Directories a walk does not enter, as scripts/tree_files.py's
/// WALK_SKIPS: git's own files, build output and installed packages.
const WALK_SKIPS: &[&str] = &[".git", "target", "node_modules"];

/// Every file under `root`, sorted, named as git names a tracked file.
pub fn walked(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, name: &str, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("a directory of the tree") {
            let entry = entry.expect("an entry");
            let file = entry.file_name().into_string().expect("UTF-8 names");
            let path = if name.is_empty() {
                file.clone()
            } else {
                format!("{name}/{file}")
            };
            // A symlink is one entry, as git tracks it: never entered.
            if entry.file_type().expect("its type").is_dir() {
                if !WALK_SKIPS.contains(&file.as_str()) {
                    walk(&entry.path(), &path, out);
                }
            } else {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, "", &mut out);
    out.sort();
    out
}

/// The files of the tree at `root`: in a checkout, the ones `git` lists;
/// in the commit hook's copy of the staged files, which is no repository,
/// every file under it, which are exactly the staged files. A checkout has
/// `.git` at its root: a directory, or in a worktree a file.
pub fn listed(root: &Path, git: &dyn Fn() -> Vec<String>) -> Vec<String> {
    if root.join(".git").exists() {
        git()
    } else {
        walked(root)
    }
}

/// The tracked files of the repository at `root`.
pub fn tracked_files(root: &Path) -> Vec<String> {
    listed(root, &|| git_ls_files(root))
}

fn git_ls_files(root: &Path) -> Vec<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z"])
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git ls-files: {:?}", out.status);
    String::from_utf8(out.stdout)
        .expect("tracked paths are UTF-8")
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}
