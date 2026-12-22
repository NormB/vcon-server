// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A scale run from a prepared directory (`SCALE_PREPARE`, then
//! `SCALE_PREPARED`) serves the same catalog as a run that makes its own
//! files: the same tenants, each key file naming the same tenant, and a
//! stored vCon read back the same. Runs compared against each other then
//! measure the same thing whichever way they were set up.
//!
//! scripts/scale-run.sh is run whole with this build's server, and with a
//! stand-in for vcon-scale that reads the catalog through the server's own
//! commands and its HTTPS API and writes what it found. It needs `openssl`,
//! `jq` and `curl`, as the script does.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The stand-in for vcon-scale, given the arguments scale-run.sh passes:
/// writes to `$STUB_OUT` the tenants' names, each key file with the name
/// of the tenant its key belongs to, and a stored vCon's status and what
/// reading it back gives.
const STUB: &str = r#"#!/bin/sh
set -eu
keys="" one=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --url) url=$2; shift 2 ;;
    --ca) ca=$2; shift 2 ;;
    --key-dir) keys=$2; shift 2 ;;
    --key-file) one=$2; shift 2 ;;
    --data-dir) data=$2; shift 2 ;;
    *) shift ;;
  esac
done
cfg="$(dirname "$data")/vcon-server.toml"
"$VCON_SERVER" tenant list --config "$cfg" > "$STUB_OUT/tenants.json"
jq -r .name "$STUB_OUT/tenants.json" | sort > "$STUB_OUT/tenants"
if [ -n "$keys" ]; then files=$(ls "$keys" | sort); else files=$(basename "$one"); keys=$(dirname "$one"); fi
: > "$STUB_OUT/keys"
for f in $files; do
  tenant=$(curl -sS --max-time 30 --cacert "$ca" "$url/key" -H "Authorization: Bearer $(cat "$keys/$f")" | jq -r .tenant)
  name=$(jq -r --arg id "$tenant" 'select(.id == $id) | .name' "$STUB_OUT/tenants.json")
  echo "$f $name" >> "$STUB_OUT/keys"
done
first="$keys/$(echo "$files" | head -n 1)"
uuid=01a07da8-c2bb-83e5-b9a2-279e0d16bc46
printf '{"vcon":"0.5.0","uuid":"%s","created_at":"2026-10-27T12:00:00Z","parties":[{"tel":"+15555550101","name":"Caller Example"}],"dialog":[],"attachments":[],"analysis":[]}' \
  "$uuid" > "$STUB_OUT/sent"
curl -sS --max-time 30 -o /dev/null -w '%{http_code}\n' --cacert "$ca" "$url/vcons" \
  -H "Authorization: Bearer $(cat "$first")" -H "Content-Type: application/vcon" \
  --data-binary @"$STUB_OUT/sent" > "$STUB_OUT/stored"
curl -sS --max-time 30 --cacert "$ca" "$url/vcons/$uuid" -H "Authorization: Bearer $(cat "$first")" \
  | jq -c '{uuid, parties}' > "$STUB_OUT/read"
"#;

/// The repository's root.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository root")
}

/// Runs scripts/scale-run.sh with this build's server and the stand-in,
/// with `env` added, its stand-in's findings in `out`; the script's exit
/// status and stderr.
fn scale_run(dir: &Path, out: &Path, env: &[(&str, String)]) -> (Option<i32>, String) {
    let stub = dir.join("stub-scale");
    if !stub.exists() {
        std::fs::write(&stub, STUB).expect("stand-in written");
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755))
            .expect("stand-in made executable");
    }
    std::fs::create_dir_all(out).expect("findings directory");
    let parent = dir.join("parent");
    std::fs::create_dir_all(&parent).expect("parent directory");
    let server = env!("CARGO_BIN_EXE_vcon-server");
    let mut command = Command::new("timeout");
    command
        .arg("300")
        .arg("bash")
        .arg(root().join("scripts/scale-run.sh"))
        .arg(server)
        .arg(&stub)
        .arg("1")
        .arg(dir.join("run.json"))
        .arg(&parent)
        .env("VCON_SERVER", server)
        .env("STUB_OUT", out)
        .env("SCALE_DISK", "test disk")
        .env("SCALE_START_SECONDS", "120");
    for name in [
        "SCALE_WRITERS",
        "SCALE_CATALOG",
        "SCALE_TENANTS",
        "SCALE_ACTIVE",
        "SCALE_PREPARE",
        "SCALE_PREPARED",
    ] {
        command.env_remove(name);
    }
    for (name, value) in env {
        command.env(name, value);
    }
    let done = command.output().expect("scale-run.sh runs");
    (
        done.status.code(),
        String::from_utf8_lossy(&done.stderr).into_owned(),
    )
}

/// What the stand-in found, file by file.
fn findings(out: &Path) -> Vec<(String, String)> {
    ["tenants", "keys", "stored", "read"]
        .into_iter()
        .map(|name| {
            let text = std::fs::read_to_string(out.join(name))
                .unwrap_or_else(|e| format!("(no {name}: {e})"));
            (name.to_owned(), text)
        })
        .collect()
}

/// Makes a directory writable again when dropped, so the temporary
/// directory around a read-only preparation can be removed whether the
/// test passed or not.
struct Writable(PathBuf);

impl Drop for Writable {
    fn drop(&mut self) {
        if self.0.exists() {
            let _ = Command::new("chmod")
                .arg("-R")
                .arg("u+w")
                .arg(&self.0)
                .status();
        }
    }
}

#[test]
fn a_prepared_run_serves_the_same_catalog_as_one_that_makes_its_own() {
    let dir = tempfile::tempdir().expect("temp dir");
    // Dropped before `dir`: declared after it.
    let _writable = Writable(dir.path().to_owned());
    let made = dir.path().join("made");
    let (status, stderr) = scale_run(dir.path(), &made, &[("SCALE_TENANTS", "3".to_owned())]);
    assert_eq!(
        status,
        Some(0),
        "the run that makes its files passes: {stderr}"
    );

    let log = std::fs::read_to_string(dir.path().join("run-server.log"))
        .expect("the server's lines are beside the result");
    assert!(
        log.contains(" serving listen=") && !log.contains("request_id="),
        "the server's own lines, and none of a request: {log}"
    );

    let prepared = dir.path().join("prepared");
    let prep_out = dir.path().join("prep-out");
    let (status, stderr) = scale_run(
        dir.path(),
        &prep_out,
        &[
            ("SCALE_TENANTS", "3".to_owned()),
            ("SCALE_PREPARE", prepared.display().to_string()),
        ],
    );
    assert_eq!(status, Some(0), "the preparation passes: {stderr}");
    let from = dir.path().join("from-prepared");
    let (status, stderr) = scale_run(
        dir.path(),
        &from,
        &[("SCALE_PREPARED", prepared.display().to_string())],
    );
    assert_eq!(
        status,
        Some(0),
        "the run from the preparation passes: {stderr}"
    );

    let made = findings(&made);
    assert_eq!(
        made,
        vec![
            ("tenants".to_owned(), "scale\nscale-2\nscale-3\n".to_owned()),
            (
                "keys".to_owned(),
                "000001.key scale\n000002.key scale-2\n000003.key scale-3\n".to_owned()
            ),
            ("stored".to_owned(), "201\n".to_owned()),
            (
                "read".to_owned(),
                concat!(
                    r#"{"uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","#,
                    r#""parties":[{"tel":"+15555550101","name":"Caller Example"}]}"#,
                    "\n"
                )
                .to_owned()
            ),
        ],
        "three tenants, key file i belonging to tenant i, the vCon stored and read back"
    );
    let from = findings(&from);
    assert_eq!(
        from, made,
        "the run from the preparation found the same catalog"
    );
}
