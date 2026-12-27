// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The server checkpoint's form, its making from the logs' newest
//! checkpoints, a log's standing against it, and the inclusion proofs
//! that show one log's checkpoint in it.

use super::{
    COVERED_LEN, Covered, LogKey, ServerPayload, Standing, StoredServer, anchor_n, anchor_standing,
    checkpoint_line, covered_bytes, covered_from, covers_the_same, inclusion_proof, key_line, make,
    standing, unset_notice, verify_inclusion,
};
use crate::audit::chain::{self, Frontier, Hash, Log, sha256};
use crate::audit::checkpoint::{PayloadError, SignatureScheme, Signer, verify_signature};
use crate::audit::tree::{PublicKey, Stored};
use crate::ids::TenantId;

const DEPLOYMENT: [u8; 16] = [0x0d; 16];
const AT: &str = "2026-11-27T21:00:00Z";

fn tenant(byte: u8) -> LogKey {
    LogKey::from(Log::Tenant(TenantId([byte; 16])))
}

fn covered(log: LogKey, n: u64, byte: u8) -> Covered {
    Covered {
        log,
        n,
        hash: [byte; 32],
    }
}

fn signer() -> Signer {
    Signer::from_seed(SignatureScheme::Ed25519, &[0x51; 32])
}

#[test]
fn a_start_says_that_no_anchor_file_is_set_and_nothing_with_one() {
    let file = std::path::Path::new("/mnt/anchor/vcon-server.log");
    assert_eq!(unset_notice(Some(file)), None, "it is set");
    let text = unset_notice(None).expect("a notice");
    for words in [
        "audit.anchor.file is not set",
        "removes the tenants made since",
        "outside data_dir",
    ] {
        assert!(text.contains(words), "{words:?} in {text}");
    }
}

fn three() -> Vec<Covered> {
    vec![
        covered(tenant(0x30), 5, 1),
        covered(LogKey::from(Log::Admin), 9, 2),
        covered(tenant(0x10), 7, 3),
    ]
}

fn first() -> StoredServer {
    make(None, three(), DEPLOYMENT, AT.to_owned(), &signer()).expect("made")
}

fn payload(stored: &StoredServer) -> ServerPayload {
    ServerPayload::from_bytes(&stored.payload).expect("parses")
}

fn leaves(covered: &[Covered]) -> Vec<Hash> {
    covered.iter().map(Covered::leaf).collect()
}

/// A plain RFC 9162 PATH(m, D[n]), written from the RFC's recursion.
fn path(leaves: &[Hash], m: usize) -> Vec<Hash> {
    let n = leaves.len();
    if n == 1 {
        return Vec::new();
    }
    let k = (0..)
        .map(|i| 1_usize << i)
        .take_while(|k| *k < n)
        .last()
        .expect("n > 1");
    if m < k {
        let mut p = path(&leaves[..k], m);
        p.push(chain::tree_hash(&leaves[k..]));
        p
    } else {
        let mut p = path(&leaves[k..], m - k);
        p.push(chain::tree_hash(&leaves[..k]));
        p
    }
}

fn hashes(count: usize) -> Vec<Hash> {
    (0..count)
        .map(|i| sha256(&u64::try_from(i).expect("small").to_be_bytes()))
        .collect()
}

// Success.

#[test]
fn a_payload_reads_back_as_written() {
    let p = payload(&first());
    assert_eq!(
        ServerPayload::from_bytes(&p.to_bytes()),
        Ok(p.clone()),
        "round trip"
    );
}

#[test]
fn the_payload_bytes_are_pinned() {
    let p = ServerPayload {
        deployment: [0x0d; 16],
        n: 2,
        logs: 3,
        root: [0xaa; 32],
        at: "2026-11-27T21:00:00Z".to_owned(),
        prev: [0xbb; 32],
        alg: 1,
        key_id: [0xcc; 16],
    };
    let expected = [
        b"vcon-server/server-checkpoint/1\0".to_vec(),
        vec![0x0d; 16],
        2_u64.to_be_bytes().to_vec(),
        3_u64.to_be_bytes().to_vec(),
        vec![0xaa; 32],
        20_u32.to_be_bytes().to_vec(),
        b"2026-11-27T21:00:00Z".to_vec(),
        vec![0xbb; 32],
        vec![1],
        vec![0xcc; 16],
    ]
    .concat();
    assert_eq!(p.to_bytes(), expected, "the form, field by field");
}

#[test]
fn a_leaf_is_pinned() {
    let c = covered(tenant(0x10), 7, 3);
    let bytes = [
        vec![0],
        b"vcon-server/server-leaf/1\0".to_vec(),
        vec![0],
        vec![0x10; 16],
        7_u64.to_be_bytes().to_vec(),
        vec![3; 32],
    ]
    .concat();
    assert_eq!(c.leaf(), sha256(&bytes), "the leaf's bytes");
}

#[test]
fn the_first_server_checkpoint_is_number_one_with_no_prev() {
    let p = payload(&first());
    assert_eq!((p.n, p.prev), (1, [0; 32]), "the first");
    assert_eq!(p.logs, 3, "three logs");
    assert_eq!(p.deployment, DEPLOYMENT, "the deployment");
    assert_eq!(p.at, AT, "the time");
}

#[test]
fn the_logs_are_covered_in_log_order() {
    let stored = first();
    let order: Vec<LogKey> = stored.covered.iter().map(|c| c.log).collect();
    assert_eq!(
        order,
        vec![tenant(0x10), tenant(0x30), LogKey::from(Log::Admin)],
        "tenants by id (kind 0), then the admin log (kind 1)"
    );
    assert_eq!(
        payload(&stored).root,
        chain::tree_hash(&leaves(&stored.covered)),
        "the root over the leaves in that order"
    );
}

#[test]
fn the_signature_verifies_with_the_signers_key() {
    let stored = first();
    assert!(
        verify_signature(1, signer().public_key(), &stored.payload, &stored.signature),
        "verifies"
    );
    assert_eq!(stored.key_id, signer().key_id(), "names the key");
}

#[test]
fn the_next_server_checkpoint_names_the_one_before() {
    let one = first();
    let two = make(Some(&one), three(), DEPLOYMENT, AT.to_owned(), &signer()).expect("made");
    let (p1, p2) = (payload(&one), payload(&two));
    assert_eq!(p2.n, 2, "the second");
    assert_eq!(p2.prev, p1.hash(), "prev");
    assert_eq!(two.n, 2, "stored under its number");
}

#[test]
fn the_line_names_n_root_and_hash() {
    let p = payload(&first());
    assert_eq!(
        p.line(),
        format!(
            "audit_checkpoint n=1 root={} hash={}",
            chain::hex(&p.root),
            chain::hex(&p.hash())
        ),
        "the stderr line"
    );
}

#[test]
fn covered_logs_read_back_from_their_stored_form() {
    let stored = first();
    let bytes = covered_bytes(&stored.covered);
    assert_eq!(bytes.len(), 3 * COVERED_LEN, "57 bytes each");
    assert_eq!(covered_from(&bytes), Some(stored.covered), "round trip");
}

#[test]
fn every_leaf_has_a_proof_that_verifies() {
    for count in 1..=17 {
        let leaves = hashes(count);
        let root = chain::tree_hash(&leaves);
        for m in 0..count {
            let proof = inclusion_proof(&leaves, m).expect("a leaf");
            assert_eq!(proof, path(&leaves, m), "the RFC's path, {m} of {count}");
            assert!(
                verify_inclusion(&leaves[m], m as u64, count as u64, &proof, &root),
                "verifies, {m} of {count}"
            );
        }
    }
}

#[test]
fn a_log_at_its_covered_checkpoint_is_whole() {
    let c = covered(tenant(1), 5, 9);
    assert_eq!(
        standing(Some(&c), Some((5, [9; 32])), Some([9; 32])),
        Standing::Whole,
        "the same"
    );
}

#[test]
fn a_log_past_its_covered_checkpoint_is_whole() {
    let c = covered(tenant(1), 5, 9);
    assert_eq!(
        standing(Some(&c), Some((8, [1; 32])), Some([9; 32])),
        Standing::Whole,
        "a later one, the covered one still held"
    );
}

#[test]
fn a_log_past_its_covered_place_without_the_covered_checkpoint_differs() {
    // TLA+ finding 6: a copy from another history, ahead in n, that lacks
    // the covered checkpoint.
    let c = covered(tenant(1), 5, 9);
    assert_eq!(
        standing(Some(&c), Some((8, [1; 32])), None),
        Standing::Differs,
        "no checkpoint at the covered place"
    );
}

#[test]
fn a_log_past_its_covered_place_with_another_checkpoint_there_differs() {
    let c = covered(tenant(1), 5, 9);
    assert_eq!(
        standing(Some(&c), Some((8, [1; 32])), Some([8; 32])),
        Standing::Differs,
        "another checkpoint at the covered place"
    );
}

// Failure.

#[test]
fn a_log_behind_its_covered_checkpoint_is_behind() {
    let c = covered(tenant(1), 5, 9);
    assert_eq!(
        standing(Some(&c), Some((4, [9; 32])), None),
        Standing::Behind,
        "older copy"
    );
}

#[test]
fn a_log_with_no_checkpoint_left_is_behind() {
    let c = covered(tenant(1), 5, 9);
    assert_eq!(
        standing(Some(&c), None, None),
        Standing::Behind,
        "its checkpoints gone"
    );
}

#[test]
fn a_log_with_another_checkpoint_at_the_same_n_differs() {
    let c = covered(tenant(1), 5, 9);
    assert_eq!(
        standing(Some(&c), Some((5, [8; 32])), Some([8; 32])),
        Standing::Differs,
        "another history"
    );
}

#[test]
fn a_payload_of_another_form_is_refused() {
    let mut bytes = payload(&first()).to_bytes();
    bytes[0] ^= 1;
    assert_eq!(
        ServerPayload::from_bytes(&bytes),
        Err(PayloadError::Form),
        "form"
    );
}

#[test]
fn a_short_payload_is_refused() {
    let bytes = payload(&first()).to_bytes();
    assert_eq!(
        ServerPayload::from_bytes(&bytes[..bytes.len() - 1]),
        Err(PayloadError::Short),
        "short"
    );
}

#[test]
fn a_long_payload_is_refused() {
    let mut bytes = payload(&first()).to_bytes();
    bytes.push(0);
    assert_eq!(
        ServerPayload::from_bytes(&bytes),
        Err(PayloadError::Long),
        "long"
    );
}

#[test]
fn a_tenant_checkpoint_payload_is_not_a_server_payload() {
    let tenant_form = b"vcon-server/audit-checkpoint/1\0".to_vec();
    assert_eq!(
        ServerPayload::from_bytes(&tenant_form),
        Err(PayloadError::Form),
        "form"
    );
}

#[test]
fn a_proof_of_another_leaf_does_not_verify() {
    let leaves = hashes(9);
    let root = chain::tree_hash(&leaves);
    let proof = inclusion_proof(&leaves, 3).expect("a leaf");
    assert!(
        !verify_inclusion(&leaves[4], 3, 9, &proof, &root),
        "another leaf"
    );
    assert!(
        !verify_inclusion(&leaves[3], 4, 9, &proof, &root),
        "another index"
    );
    // A size whose path has another length. Sizes 9 and 10 give leaf 3 a
    // path of the same shape, so there the root, which the signed payload
    // binds to its size, is what tells them apart (RFC 9162 section 2.1.3, the verification).
    assert!(
        !verify_inclusion(&leaves[3], 3, 17, &proof, &root),
        "another size"
    );
    assert!(
        !verify_inclusion(&leaves[3], 3, 9, &proof[1..], &root),
        "a short proof"
    );
}

#[test]
fn a_proof_against_another_root_does_not_verify() {
    let leaves = hashes(6);
    let proof = inclusion_proof(&leaves, 2).expect("a leaf");
    assert!(
        !verify_inclusion(&leaves[2], 2, 6, &proof, &[0; 32]),
        "another root"
    );
}

#[test]
fn a_stored_form_of_part_of_an_entry_is_refused() {
    let bytes = covered_bytes(&first().covered);
    assert_eq!(
        covered_from(&bytes[..bytes.len() - 1]),
        None,
        "not whole entries"
    );
}

#[test]
fn a_previous_checkpoint_that_does_not_parse_is_refused() {
    let mut one = first();
    one.payload.truncate(5);
    assert!(
        make(Some(&one), three(), DEPLOYMENT, AT.to_owned(), &signer()).is_err(),
        "refused"
    );
}

#[test]
fn a_changed_payload_does_not_verify() {
    let stored = first();
    let mut bytes = stored.payload.clone();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    assert!(
        !verify_signature(1, signer().public_key(), &bytes, &stored.signature),
        "the signature is of the payload"
    );
}

// Edge.

#[test]
fn a_log_the_server_checkpoint_does_not_cover_is_whole() {
    assert_eq!(standing(None, None, None), Standing::Whole, "a new tenant");
    assert_eq!(
        standing(None, Some((3, [1; 32])), None),
        Standing::Whole,
        "a new tenant"
    );
}

#[test]
fn a_server_checkpoint_of_no_log_has_the_empty_root() {
    let stored = make(None, Vec::new(), DEPLOYMENT, AT.to_owned(), &signer()).expect("made");
    let p = payload(&stored);
    assert_eq!((p.logs, p.root), (0, chain::empty_root()), "no log");
}

#[test]
fn a_log_named_twice_is_covered_once() {
    let mut twice = three();
    twice.push(covered(tenant(0x10), 7, 3));
    let stored = make(None, twice, DEPLOYMENT, AT.to_owned(), &signer()).expect("made");
    assert_eq!(stored.covered.len(), 3, "once");
}

#[test]
fn a_tree_of_one_leaf_has_an_empty_proof() {
    let leaves = hashes(1);
    assert_eq!(inclusion_proof(&leaves, 0), Some(Vec::new()), "empty");
    assert!(
        verify_inclusion(&leaves[0], 0, 1, &[], &leaves[0]),
        "the leaf is the root"
    );
}

#[test]
fn no_proof_is_given_past_the_last_leaf() {
    assert_eq!(inclusion_proof(&hashes(4), 4), None, "past the end");
    assert_eq!(inclusion_proof(&[], 0), None, "an empty tree");
}

#[test]
fn an_index_past_the_size_does_not_verify() {
    let leaves = hashes(2);
    assert!(
        !verify_inclusion(&leaves[0], 2, 2, &[leaves[1]], &chain::tree_hash(&leaves)),
        "past the end"
    );
}

#[test]
fn the_admin_log_is_one_key() {
    assert_eq!(
        LogKey::from(Log::Admin),
        LogKey {
            kind: 1,
            id: [0; 16]
        },
        "kind 1, no id"
    );
}

#[test]
fn proofs_hold_at_powers_of_two_and_one_past() {
    for count in [2_usize, 4, 8, 16, 32, 33, 64, 65] {
        let leaves = hashes(count);
        let root = chain::tree_hash(&leaves);
        for m in [0, count / 2, count - 1] {
            let proof = inclusion_proof(&leaves, m).expect("a leaf");
            assert!(
                verify_inclusion(&leaves[m], m as u64, count as u64, &proof, &root),
                "{m} of {count}"
            );
        }
    }
}

/// The anchor file's text holding `stored`'s line, and `more` after it.
fn anchored(stored: &StoredServer, more: &str) -> String {
    format!("{}\n{more}", payload(stored).line())
}

fn second() -> StoredServer {
    let first = first();
    make(Some(&first), three(), DEPLOYMENT, AT.to_owned(), &signer()).expect("made")
}

#[test]
fn a_missing_or_empty_anchor_file_is_whole() {
    assert_eq!(
        anchor_standing("", Some(&first()), None),
        Standing::Whole,
        "empty"
    );
    assert_eq!(
        anchor_standing("", None, None),
        Standing::Whole,
        "nothing on either side"
    );
}

#[test]
fn an_anchor_naming_the_newest_server_checkpoint_is_whole() {
    let first = first();
    assert_eq!(
        anchor_standing(&anchored(&first, ""), Some(&first), Some(&first)),
        Standing::Whole,
        "the same line"
    );
}

#[test]
fn a_server_checkpoint_past_the_anchor_is_whole() {
    // The anchor line is written after the commit: a crash between the two
    // leaves the database one ahead of the file.
    let first = first();
    assert_eq!(
        anchor_standing(&anchored(&first, ""), Some(&second()), Some(&first)),
        Standing::Whole,
        "the database ahead of its anchor is not a rollback"
    );
}

#[test]
fn an_anchor_past_the_newest_server_checkpoint_is_behind() {
    let second = second();
    assert_eq!(
        anchor_standing(&anchored(&second, ""), Some(&first()), None),
        Standing::Behind,
        "server.sqlite put back from an older copy"
    );
}

#[test]
fn an_anchor_with_no_server_checkpoint_at_all_is_behind() {
    assert_eq!(
        anchor_standing(&anchored(&first(), ""), None, None),
        Standing::Behind,
        "every server checkpoint gone"
    );
}

#[test]
fn another_server_checkpoint_at_the_anchors_n_differs() {
    let first = first();
    let other = make(None, three(), [0x0e; 16], AT.to_owned(), &signer()).expect("made");
    assert_eq!(payload(&other).n, payload(&first).n, "the same n");
    assert_eq!(
        anchor_standing(&anchored(&first, ""), Some(&other), Some(&other)),
        Standing::Differs,
        "another history at the same place"
    );
}

#[test]
fn only_the_last_line_of_the_anchor_counts() {
    let (first, second) = (first(), second());
    let text = format!("{}\n{}\n", payload(&first).line(), payload(&second).line());
    assert_eq!(
        anchor_standing(&text, Some(&second), Some(&second)),
        Standing::Whole,
        "the newest line"
    );
    assert_eq!(
        anchor_standing(&text, Some(&first), None),
        Standing::Behind,
        "one behind it"
    );
}

#[test]
fn a_last_line_cut_by_a_crash_is_not_read() {
    // The line and its newline are one append: a line with no newline was
    // cut while written, and the one before it is the newest.
    let (first, second) = (first(), second());
    let line = payload(&second).line();
    let text = anchored(&first, &line[..line.len() / 2]);
    assert_eq!(
        anchor_standing(&text, Some(&first), Some(&first)),
        Standing::Whole,
        "the cut line is skipped"
    );
}

#[test]
fn a_whole_last_line_that_does_not_parse_differs() {
    let first = first();
    for line in [
        "junk\n",
        "audit_checkpoint n=x root=00 hash=00\n",
        "audit_checkpoint\n",
    ] {
        assert_eq!(
            anchor_standing(&anchored(&first, line), Some(&first), None),
            Standing::Differs,
            "{line:?} is not a line the server wrote"
        );
    }
}

#[test]
fn an_anchor_line_with_a_changed_hash_differs() {
    let first = first();
    let line = payload(&first).line();
    let other = if line.ends_with('0') { '1' } else { '0' };
    let changed = format!("{}{other}\n", &line[..line.len() - 1]);
    assert_ne!(changed.trim_end(), line, "changed");
    assert_eq!(
        anchor_standing(&changed, Some(&first), Some(&first)),
        Standing::Differs,
        "the hash is compared"
    );
}

// The anchor's newest line against the server checkpoint of its n when
// server.sqlite is ahead of it (TLA+ finding 4): not the n alone.

#[test]
fn an_anchor_line_of_another_history_differs_though_server_sqlite_is_ahead() {
    // server.sqlite put back to a copy whose checkpoint 1 is not the one
    // the anchor holds, and whose checkpoint 2 came after it.
    let first = first();
    let other = make(None, three(), [0x0e; 16], AT.to_owned(), &signer()).expect("made");
    let ahead = make(Some(&other), three(), [0x0e; 16], AT.to_owned(), &signer()).expect("made");
    assert_eq!(payload(&ahead).n, 2, "ahead of the line");
    assert_eq!(
        anchor_standing(&anchored(&first, ""), Some(&ahead), Some(&other)),
        Standing::Differs,
        "checkpoint 1 of server.sqlite is not the anchor's"
    );
}

#[test]
fn an_anchor_line_whose_n_server_sqlite_lacks_differs() {
    let first = first();
    assert_eq!(
        anchor_standing(&anchored(&first, ""), Some(&second()), None),
        Standing::Differs,
        "no server checkpoint at the line's n"
    );
}

#[test]
fn a_server_checkpoint_of_another_n_is_not_the_lines() {
    // What the caller looked up must be the line's n: another one is not
    // read as the line's.
    let (first, second) = (first(), second());
    assert_eq!(
        anchor_standing(&anchored(&first, ""), Some(&second), Some(&second)),
        Standing::Differs,
        "checkpoint 2 is not line 1's"
    );
}

#[test]
fn the_anchors_n_is_read_from_its_newest_whole_line() {
    let (first, second) = (first(), second());
    let line = payload(&second).line();
    assert_eq!(anchor_n(&anchored(&first, "")), Some(1), "one line");
    assert_eq!(
        anchor_n(&anchored(&first, &line[..10])),
        Some(1),
        "a cut line is not read"
    );
    assert_eq!(anchor_n(""), None, "no line");
    assert_eq!(anchor_n("junk\n"), None, "not a line the server writes");
}

// Whether a tick's logs cover what the newest server checkpoint covers
// (TLA+ finding 3): a server checkpoint is made whenever they do not.

#[test]
fn the_same_logs_in_another_order_cover_the_same() {
    let mut reordered = three();
    reordered.reverse();
    assert!(
        covers_the_same(&first(), &reordered),
        "the order a tick finds the logs in is not a change"
    );
    assert!(covers_the_same(&first(), &three()), "as made");
}

#[test]
fn a_log_named_twice_covers_the_same_as_once() {
    let mut twice = three();
    twice.push(three()[0]);
    assert!(
        covers_the_same(&first(), &twice),
        "make keeps one entry per log"
    );
}

#[test]
fn a_log_further_on_does_not_cover_the_same() {
    let mut further = three();
    further[0].n += 1;
    assert!(
        !covers_the_same(&first(), &further),
        "a newer checkpoint of one log is a change"
    );
}

#[test]
fn another_checkpoint_at_the_same_place_does_not_cover_the_same() {
    let mut other = three();
    other[1].hash = [0xee; 32];
    assert!(
        !covers_the_same(&first(), &other),
        "the hash is compared, not only n"
    );
}

#[test]
fn a_log_more_or_fewer_does_not_cover_the_same() {
    let mut more = three();
    more.push(covered(tenant(0x50), 1, 4));
    assert!(!covers_the_same(&first(), &more), "a log added");
    let fewer = three()[..2].to_vec();
    assert!(!covers_the_same(&first(), &fewer), "a log gone");
}

// The lines GET /audit/checkpoints and GET /audit/checkpoint-keys serve.

/// A log checkpoint of tenant 0x10 at `n`, whose payload is `byte`s.
fn log_checkpoint(n: u64, byte: u8) -> Stored {
    Stored {
        n,
        frontier: Frontier::from_parts(1, vec![[0xf1; 32]]).expect("one root"),
        payload: vec![byte; 40],
        signature: vec![0x5e; 64],
        key_id: [0x4b; 16],
        at: AT.to_owned(),
    }
}

/// A server checkpoint covering tenant 0x10's log at `stored`, and two
/// other logs.
fn covering(previous: Option<&StoredServer>, stored: &Stored) -> StoredServer {
    let mine = Covered {
        log: tenant(0x10),
        n: stored.n,
        hash: sha256(&stored.payload),
    };
    let others = vec![
        covered(tenant(0x30), 5, 1),
        covered(LogKey::from(Log::Admin), 9, 2),
    ];
    make(
        previous,
        [others, vec![mine]].concat(),
        DEPLOYMENT,
        AT.to_owned(),
        &signer(),
    )
    .expect("made")
}

fn json(line: &str) -> serde_json::Value {
    assert!(line.ends_with('\n'), "one whole line: {line:?}");
    serde_json::from_str(line).expect("JSON")
}

#[test]
fn a_checkpoint_line_holds_what_a_verifier_reads() {
    let stored = log_checkpoint(3, 0xa0);
    let line = json(&checkpoint_line(
        Log::Tenant(TenantId([0x10; 16])),
        &stored,
        &[],
    ));
    assert_eq!(line["n"], 3, "the records covered");
    assert_eq!(line["at"], AT, "when");
    assert_eq!(line["key_id"], chain::hex(&[0x4b; 16]), "the signing key");
    assert_eq!(line["payload"], chain::hex(&[0xa0; 40]), "the payload");
    assert_eq!(line["signature"], chain::hex(&[0x5e; 64]), "the signature");
    assert_eq!(
        line["frontier"],
        serde_json::json!([chain::hex(&[0xf1; 32])]),
        "the frontier's roots"
    );
}

#[test]
fn a_checkpoint_no_server_checkpoint_covers_has_a_null_server() {
    let stored = log_checkpoint(3, 0xa0);
    let line = json(&checkpoint_line(
        Log::Tenant(TenantId([0x10; 16])),
        &stored,
        &[],
    ));
    assert!(line["server"].is_null(), "not covered yet: {line}");
}

#[test]
fn a_covered_checkpoint_carries_a_proof_that_verifies() {
    let stored = log_checkpoint(3, 0xa0);
    let server = covering(None, &stored);
    let line = json(&checkpoint_line(
        Log::Tenant(TenantId([0x10; 16])),
        &stored,
        std::slice::from_ref(&server),
    ));
    let at = &line["server"];
    assert_eq!(at["n"], 1, "the server checkpoint's number");
    assert_eq!(at["payload"], chain::hex(&server.payload), "its payload");
    assert_eq!(
        at["signature"],
        chain::hex(&server.signature),
        "its signature"
    );
    let index = at["index"].as_u64().expect("an index");
    let size = at["size"].as_u64().expect("a size");
    assert_eq!(size, 3, "three logs");
    let proof: Vec<Hash> = at["proof"]
        .as_array()
        .expect("a proof")
        .iter()
        .map(|h| {
            let bytes = hex_bytes(h.as_str().expect("hex"));
            bytes.try_into().expect("32 bytes")
        })
        .collect();
    let leaf = Covered {
        log: tenant(0x10),
        n: 3,
        hash: sha256(&stored.payload),
    }
    .leaf();
    assert!(
        verify_inclusion(&leaf, index, size, &proof, &payload(&server).root),
        "the proof shows the log's leaf in the server root"
    );
}

/// Held by mutation B21: the log is the second leaf, so a proof of the
/// first does not verify.
#[test]
fn a_proof_of_a_log_past_the_first_leaf_verifies() {
    let stored = log_checkpoint(3, 0xa0);
    let mine = Covered {
        log: tenant(0x40),
        n: 3,
        hash: sha256(&stored.payload),
    };
    let server = make(
        None,
        vec![
            covered(tenant(0x10), 5, 1),
            mine,
            covered(LogKey::from(Log::Admin), 9, 2),
        ],
        DEPLOYMENT,
        AT.to_owned(),
        &signer(),
    )
    .expect("made");
    let line = json(&checkpoint_line(
        Log::Tenant(TenantId([0x40; 16])),
        &stored,
        std::slice::from_ref(&server),
    ));
    let at = &line["server"];
    assert_eq!(at["index"], 1, "the second leaf");
    let proof: Vec<Hash> = at["proof"]
        .as_array()
        .expect("a proof")
        .iter()
        .map(|h| {
            hex_bytes(h.as_str().expect("hex"))
                .try_into()
                .expect("32 bytes")
        })
        .collect();
    assert!(
        verify_inclusion(&mine.leaf(), 1, 3, &proof, &payload(&server).root),
        "the proof is of the second leaf"
    );
}

#[test]
fn the_first_server_checkpoint_that_covers_it_is_named() {
    let stored = log_checkpoint(3, 0xa0);
    let one = covering(None, &stored);
    let two = covering(Some(&one), &stored);
    let line = json(&checkpoint_line(
        Log::Tenant(TenantId([0x10; 16])),
        &stored,
        &[one, two],
    ));
    assert_eq!(line["server"]["n"], 1, "the first that covers it");
}

#[test]
fn a_server_checkpoint_of_another_checkpoint_of_the_log_is_not_named() {
    let older = log_checkpoint(2, 0xb0);
    let server = covering(None, &older);
    let stored = log_checkpoint(3, 0xa0);
    let line = json(&checkpoint_line(
        Log::Tenant(TenantId([0x10; 16])),
        &stored,
        &[server],
    ));
    assert!(line["server"].is_null(), "it covers n 2, not n 3: {line}");
}

#[test]
fn a_server_checkpoint_of_the_same_n_with_another_hash_is_not_named() {
    let other = log_checkpoint(3, 0xb0);
    let server = covering(None, &other);
    let stored = log_checkpoint(3, 0xa0);
    let line = json(&checkpoint_line(
        Log::Tenant(TenantId([0x10; 16])),
        &stored,
        &[server],
    ));
    assert!(line["server"].is_null(), "another payload at n 3: {line}");
}

#[test]
fn a_server_checkpoint_of_another_log_is_not_named() {
    let stored = log_checkpoint(3, 0xa0);
    let server = covering(None, &stored);
    let line = json(&checkpoint_line(
        Log::Tenant(TenantId([0x30; 16])),
        &stored,
        &[server],
    ));
    assert!(line["server"].is_null(), "tenant 0x30's log: {line}");
}

#[test]
fn a_key_line_names_the_public_key_and_its_algorithm() {
    let line = json(&key_line(&PublicKey {
        ordinal: 1,
        key_id: [0x4b; 16],
        public: vec![0x9a; 32],
    }));
    assert_eq!(
        line,
        serde_json::json!({
            "ordinal": 1,
            "key_id": chain::hex(&[0x4b; 16]),
            "alg": "ed25519",
            "public": chain::hex(&[0x9a; 32]),
        }),
        "the whole line"
    );
}

/// The bytes of lower-case hex text.
fn hex_bytes(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}
