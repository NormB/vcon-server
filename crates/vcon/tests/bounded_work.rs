// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The work and the memory of reading a vCon stay near linear in its
//! length, whatever its lists hold: each body here is of a few megabytes and
//! repeats what a sender chooses, and is read well inside a time that a
//! comparison of every pair would pass many times over.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::mpsc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Map, Value, json};

use vcon::decrypt::{DecryptError, KeyDecrypter, decrypt};
use vcon::external::references;
use vcon::read::{Limits, MAX_RECIPIENTS, MAX_SIGNATURES, Rejection, inspect};
use vcon::rules::Version;
use vcon::write::{ContentHash, CryptoError, Integrity, Zeroizing};

const T: &str = "2026-10-23T12:00:00Z";
const LIMITS: Limits = Limits::new(1 << 26);

/// The time one body may take. A test build on a loaded machine reads each
/// in a second or two.
const PATIENCE: Duration = Duration::from_secs(20);

/// What `work` answers, which it must within [`PATIENCE`].
fn in_time<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, finished) = mpsc::channel();
    // thread-detached: work that is too slow is left behind when its test fails.
    std::thread::spawn(move || {
        // The receiver is gone once the test has failed.
        let _ = done.send(work());
    });
    match finished.recv_timeout(PATIENCE) {
        Ok(answer) => answer,
        Err(e) => panic!("{what}: no answer within {PATIENCE:?}: {e}"),
    }
}

/// `count` names, no two the same.
fn names(count: usize) -> Vec<String> {
    (0..count).map(|n| format!("x{n}")).collect()
}

/// A vCon of 0.5.0 that keeps every rule, with the members of `more`.
fn vcon(more: Value) -> Value {
    let mut vcon = json!({
        "vcon": "0.5.0",
        "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
        "created_at": T,
        "parties": [{"name": "Alice"}, {"name": "Bob"}],
        "sessions": [{"parties": [0, 1]}],
        "dialog": [], "events": [], "analysis": [], "attachments": []
    });
    if let (Value::Object(vcon), Value::Object(more)) = (&mut vcon, more) {
        vcon.extend(more);
    }
    vcon
}

/// Reads `vcon` in time, as a reader that supports `supported`.
fn read(what: &str, vcon: &Value, supported: &[String]) -> Result<(), Rejection> {
    let body = vcon.to_string().into_bytes();
    let supported: BTreeSet<String> = supported.iter().cloned().collect();
    in_time(what, move || {
        inspect(&body, None, &LIMITS, &supported).map(|_| ())
    })
}

#[test]
fn many_extension_names_are_read_in_time() {
    let many = names(200_000);
    let listed = vcon(json!({"extensions": many}));
    assert_eq!(read("distinct extensions", &listed, &[]), Ok(()), "taken");
    let last = &many[many.len() - 1];
    let repeated = vcon(json!({"extensions": many, "critical": vec![last; 200_000]}));
    assert_eq!(
        read("critical, all in extensions", &repeated, &many),
        Ok(()),
        "each critical name is the last extension"
    );
    let required = vcon(json!({"extensions": many, "critical": many}));
    let refused = read("distinct critical names", &required, &[]);
    assert!(refused.is_err(), "a reader that supports none refuses it");
}

#[test]
fn names_that_differ_only_in_case_are_still_refused() {
    let twice = vcon(json!({"extensions": ["CC", "tags", "cc"]}));
    let Err(Rejection::Rule(broken)) = read("two names", &twice, &[]) else {
        panic!("one name twice is refused");
    };
    assert_eq!(
        broken.at.to_string(),
        "/extensions/2",
        "the second is named"
    );
}

#[test]
fn many_events_of_one_long_session_are_read_in_time() {
    let event = json!({
        "type": "consultation-start", "time": T, "sessions": 1, "party": 0,
        "transferee": 0, "transfer_target": 1, "consultation": 0
    });
    let long = vcon(json!({
        "sessions": [{"parties": [0, 1], "dialog": vec![0; 200_000]}, {"parties": [0, 1]}],
        "dialog": [{}],
        "events": vec![event; 20_000],
    }));
    assert_eq!(read("events of a session", &long, &[]), Ok(()), "taken");
}

#[test]
fn many_dialogs_and_a_long_session_are_read_in_time() {
    let long = vcon(json!({
        "sessions": [{"parties": [0, 1], "dialog": vec![0; 200_000]}],
        "dialog": vec![json!({}); 50_000],
    }));
    assert_eq!(read("dialogs of a session", &long, &[]), Ok(()), "taken");
}

#[test]
fn a_hash_written_many_times_is_computed_once() {
    let text = "x".repeat(2 << 20);
    let hash = ContentHash::sha512(text.as_bytes());
    let hashes = vec![hash.as_str().to_owned(); 20_000];
    let inline = vcon(json!({
        "sessions": [{"parties": [0, 1], "dialog": [0]}],
        "dialog": [{
            "type": "text", "start": T, "parties": 0, "mediatype": "text/plain",
            "encoding": "none", "body": text, "content_hash": hashes
        }],
    }));
    assert_eq!(read("an inline body", &inline, &[]), Ok(()), "taken");

    let Value::Object(held) = json!({
        "vcon": "0.5.0",
        "attachments": [{"url": "https://example.com/a", "content_hash": hashes}]
    }) else {
        panic!("an object")
    };
    let file = references(&held, Version::V0_5_0).remove(0);
    let bytes = text.clone().into_bytes();
    let checked = in_time("a fetched file", move || {
        file.check(&bytes, Some("text/plain")).is_ok()
    });
    assert!(checked, "the file has each hash");

    let mut hashes = vec![hash; 20_000];
    let bytes = text.into_bytes();
    let all = {
        let (hashes, bytes) = (hashes.clone(), bytes.clone());
        in_time("hashes of a file", move || {
            ContentHash::check(&hashes, &bytes)
        })
    };
    assert_eq!(all, Integrity::Verified, "each is the file's");
    hashes.push(ContentHash::sha512(b"another"));
    let one = in_time("and one that is not", move || {
        ContentHash::check(&hashes, &bytes)
    });
    assert_eq!(one, Integrity::Differs, "the last is not the file's");
}

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

#[test]
fn a_vcon_with_too_many_signatures_is_refused() {
    let payload = b64(vcon(json!({})).to_string().as_bytes());
    let signature = json!({"header": {"alg": "RS256", "x5c": ["Yw=="]}, "signature": "cw"});
    let signed = |count| json!({"payload": payload, "signatures": vec![signature.clone(); count]});
    assert_eq!(
        read("as many as allowed", &signed(MAX_SIGNATURES), &[]),
        Ok(()),
        "taken"
    );
    assert_eq!(
        read("one more", &signed(MAX_SIGNATURES + 1), &[]),
        Err(Rejection::TooManySignatures(MAX_SIGNATURES + 1)),
        "refused"
    );
}

/// A key that opens nothing and counts how often it is tried.
#[derive(Default)]
struct Tried(Cell<usize>);

impl KeyDecrypter for Tried {
    fn takes(&self, _: &str) -> bool {
        true
    }

    fn decrypt_key(&self, _: &str, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        self.0.set(self.0.get() + 1);
        Err(CryptoError::new("not wrapped for this key"))
    }
}

#[test]
fn a_jwe_with_too_many_recipients_is_refused_before_any_key_operation() {
    let encrypted = |count| {
        json!({
            "unprotected": {
                "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
                "cty": "application/vcon", "enc": "A256CBC-HS512"
            },
            "recipients": vec![json!({"header": {"alg": "RSA-OAEP"}, "encrypted_key": "AA"}); count],
            "iv": "AA", "ciphertext": "AA", "tag": "AA"
        })
    };
    let opened = |count| {
        let key = Tried::default();
        let answer = decrypt(encrypted(count).to_string().as_bytes(), &key, &[], &LIMITS);
        (answer.err(), key.0.get())
    };
    assert_eq!(
        opened(MAX_RECIPIENTS),
        (Some(DecryptError::NoRecipient), MAX_RECIPIENTS),
        "each of as many as allowed is tried"
    );
    assert_eq!(
        opened(MAX_RECIPIENTS + 1),
        (Some(DecryptError::TooManyRecipients(MAX_RECIPIENTS + 1)), 0),
        "one more, and none is"
    );
    assert_eq!(
        read("as many as allowed", &encrypted(MAX_RECIPIENTS), &[]),
        Ok(()),
        "a reader without a key takes the first"
    );
    assert_eq!(
        read("one more", &encrypted(MAX_RECIPIENTS + 1), &[]),
        Err(Rejection::TooManyRecipients(MAX_RECIPIENTS + 1)),
        "and refuses the second"
    );
}

#[test]
fn many_critical_names_are_converted_in_time() {
    let many = names(200_000);
    let old = json!({
        "vcon": "0.4.0", "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46", "created_at": T,
        "parties": [], "dialog": [], "analysis": [], "attachments": [], "critical": many
    });
    let body = old.to_string().into_bytes();
    let supported: BTreeSet<String> = many.iter().cloned().collect();
    let converted = in_time("critical names", move || {
        vcon::migrate::to_0_5_0(&body, &LIMITS, &supported)
    })
    .expect("converted");
    let converted: Map<String, Value> = serde_json::from_slice(&converted).expect("JSON");
    assert_eq!(converted["extensions"], json!(many), "each is listed once");
}
