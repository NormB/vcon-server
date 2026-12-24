// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Cryptography is called in one place: `src/crypto.rs` of this crate and of
//! the `vcon` crate, and the files under `src/crypto/`. No other source file
//! of a crate that ships names a cryptographic library, its tests aside.
//! What cannot be called through the seam is listed in [`EXCEPTIONS`] with
//! the reason.

use std::path::{Path, PathBuf};

/// How a source file names a cryptographic library.
const LIBRARIES: [&str; 18] = [
    "aws_lc_rs",
    "aws_lc_sys",
    "openssl::",
    "openssl_sys",
    "rustls_openssl",
    "ring::",
    "sha1::",
    "sha1_smol",
    "sha2::",
    "hmac::",
    "hkdf::",
    "aes::",
    "aes_gcm",
    "rsa::",
    "p256::",
    "ed25519_dalek",
    "getrandom",
    "rand::",
];

/// The files outside the seam that name one, with the name and the reason.
const EXCEPTIONS: [(&str, &str, &str); 1] = [(
    "vcon/src/write/mod.rs",
    "sha1_smol",
    "a version 8 uuid is made with SHA-1 by the vCon draft: a name, not protection",
)];

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Every `.rs` file under `dir`.
fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display())) {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// `source` without comments that fill a line and without its inline test
/// modules: from `#[cfg(test)]` before a `mod ... {` to the `}` that closes
/// it at the same indent.
fn code(source: &str) -> String {
    let mut kept = String::new();
    let mut lines = source.lines().peekable();
    while let Some(line) = lines.next() {
        let text = line.trim_start();
        if text.starts_with("//") {
            continue;
        }
        let opens = lines
            .peek()
            .is_some_and(|next| next.contains("mod ") && next.trim_end().ends_with('{'));
        if text == "#[cfg(test)]" && opens {
            let close = format!("{}}}", &line[..line.len() - text.len()]);
            for skipped in lines.by_ref() {
                if skipped == close {
                    break;
                }
            }
            continue;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    kept
}

/// The modules that `source`, the file `path`, declares for tests alone
/// (`#[cfg(test)]`, then `mod <name>;`, with `#[path = "<file>"]` between
/// them or not), each as the file or the directory it is in, without `.rs`.
fn test_modules(path: &Path, source: &str) -> Vec<PathBuf> {
    let stem = path.file_stem().expect("a file name");
    let beside = path.parent().expect("a directory");
    let dir = if ["lib", "main", "mod"].iter().any(|root| stem == *root) {
        beside.to_owned()
    } else {
        beside.join(stem)
    };
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    let named = |line: &str| Some(line.strip_suffix(';')?.split_once("mod ")?.1.to_owned());
    let mut found = Vec::new();
    for at in (0..lines.len()).filter(|&at| lines[at] == "#[cfg(test)]") {
        let next = |n: usize| lines.get(at + n).copied().unwrap_or_default();
        // A path of a module in a file is from that file's directory.
        let file = next(1)
            .strip_prefix("#[path = \"")
            .and_then(|rest| rest.strip_suffix(".rs\"]"));
        match file {
            Some(file) if named(next(2)).is_some() => found.push(beside.join(file)),
            Some(_) => {}
            None => found.extend(named(next(1)).map(|name| dir.join(name))),
        }
    }
    found
}

/// The libraries `source` names, each a word of its own.
fn named(source: &str) -> Vec<&'static str> {
    let code = code(source);
    LIBRARIES
        .into_iter()
        .filter(|name| {
            code.match_indices(name).any(|(at, _)| {
                !code[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == ':')
            })
        })
        .collect()
}

#[test]
fn only_the_seam_names_a_cryptographic_library() {
    let crates = crates();
    let mut found = Vec::new();
    let mut seen = Vec::new();
    for name in ["vcon", "vcon-server", "vcon-scale"] {
        let mut files = Vec::new();
        rust_files(&crates.join(name).join("src"), &mut files);
        let read = |file: &Path| std::fs::read_to_string(file).expect("a source file");
        let tests: Vec<PathBuf> = files
            .iter()
            .flat_map(|file| test_modules(file, &read(file)))
            .collect();
        for file in files {
            let a_test = tests
                .iter()
                .any(|test| file.starts_with(test) || file.with_extension("") == *test);
            let path = file
                .strip_prefix(&crates)
                .expect("under crates/")
                .to_string_lossy()
                .into_owned();
            if a_test || path.ends_with("/src/crypto.rs") || path.contains("/src/crypto/") {
                continue;
            }
            for library in named(&read(&file)) {
                if EXCEPTIONS
                    .iter()
                    .any(|(at, name, _)| *at == path && *name == library)
                {
                    seen.push((path.clone(), library));
                } else {
                    found.push(format!("{path}: {library}"));
                }
            }
        }
    }
    assert!(found.is_empty(), "call the seam instead: {found:#?}");
    assert_eq!(seen.len(), EXCEPTIONS.len(), "an exception not used");
}

/// The seam has no call that encrypts under a nonce its caller gives.
#[test]
fn no_call_of_the_seam_takes_a_nonce_to_encrypt() {
    let crates = crates().join("vcon-server/src");
    let mut files = vec![crates.join("crypto.rs")];
    rust_files(&crates.join("crypto"), &mut files);
    for file in files.iter().filter(|f| !f.ends_with("tests.rs")) {
        let code = code(&std::fs::read_to_string(file).expect("a source file"));
        for signature in code.split("fn ").skip(1) {
            let head = signature.split('{').next().unwrap_or_default();
            assert!(
                !head.starts_with("seal") || !head.contains("nonce:"),
                "{}: {head}",
                file.display()
            );
        }
        assert!(
            !code.contains("LessSafeKey::new") || !code.contains(".seal_in_place_append"),
            "{}: seals under a nonce of its own",
            file.display()
        );
    }
}

#[test]
fn the_reader_passes_over_tests_and_comments_alone() {
    let source = "// ring::x\nuse a;\n    #[cfg(test)]\n    mod t {\n        use ring::x;\n    }\nfn f() { sha2::y(); }\n";
    assert_eq!(
        named(source),
        ["sha2::"],
        "the code outside the test module"
    );
    assert_eq!(
        named("use String::from; let x = operand::y; rustls::crypto::aws_lc_rs::z"),
        Vec::<&str>::new(),
        "parts of other names"
    );
    assert_eq!(named("use aws_lc_rs::x;"), ["aws_lc_rs"], "a whole name");
    let source = "mod kept;\n#[cfg(test)]\nmod one;\n    #[cfg(test)]\n    pub(crate) mod two;\n";
    assert_eq!(
        test_modules(Path::new("src/api.rs"), source),
        [Path::new("src/api/one"), Path::new("src/api/two")],
        "the modules for tests alone"
    );
    let source = "#[cfg(test)]\n#[path = \"crypto_tests.rs\"]\nmod tests;\n\
                  #[path = \"b.rs\"]\nmod kept;\n#[cfg(test)]\n#[path = \"c.rs\"]\nuse x;\n";
    assert_eq!(
        test_modules(Path::new("src/seal/crypto.rs"), source),
        [Path::new("src/seal/crypto_tests")],
        "a module for tests alone in a file it names"
    );
    assert_eq!(
        test_modules(Path::new("src/lib.rs"), "#[cfg(test)]\nmod one;\n"),
        [Path::new("src/one")],
        "of the crate's root"
    );
}
