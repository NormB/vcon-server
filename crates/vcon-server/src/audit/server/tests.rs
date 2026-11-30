//! The server checkpoint's form, its making from the logs' newest
//! checkpoints, a log's standing against it, and the inclusion proofs
//! that show one log's checkpoint in it.

use super::{
    COVERED_LEN, Covered, LogKey, ServerPayload, Standing, StoredServer, anchor_standing,
    covered_bytes, covered_from, inclusion_proof, make, standing, verify_inclusion,
};
use crate::audit::chain::{self, Hash, Log, sha256};
use crate::audit::checkpoint::{PayloadError, Signer, verify_signature};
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
    Signer::from_seed(&[0x51; 32])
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
        verify_signature(&signer().public_key(), &stored.payload, &stored.signature),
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
        standing(Some(&c), Some((5, [9; 32]))),
        Standing::Whole,
        "the same"
    );
}

#[test]
fn a_log_past_its_covered_checkpoint_is_whole() {
    let c = covered(tenant(1), 5, 9);
    assert_eq!(
        standing(Some(&c), Some((8, [1; 32]))),
        Standing::Whole,
        "a later one"
    );
}

// Failure.

#[test]
fn a_log_behind_its_covered_checkpoint_is_behind() {
    let c = covered(tenant(1), 5, 9);
    assert_eq!(
        standing(Some(&c), Some((4, [9; 32]))),
        Standing::Behind,
        "older copy"
    );
}

#[test]
fn a_log_with_no_checkpoint_left_is_behind() {
    let c = covered(tenant(1), 5, 9);
    assert_eq!(
        standing(Some(&c), None),
        Standing::Behind,
        "its checkpoints gone"
    );
}

#[test]
fn a_log_with_another_checkpoint_at_the_same_n_differs() {
    let c = covered(tenant(1), 5, 9);
    assert_eq!(
        standing(Some(&c), Some((5, [8; 32]))),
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
        !verify_signature(&signer().public_key(), &bytes, &stored.signature),
        "the signature is of the payload"
    );
}

// Edge.

#[test]
fn a_log_the_server_checkpoint_does_not_cover_is_whole() {
    assert_eq!(standing(None, None), Standing::Whole, "a new tenant");
    assert_eq!(
        standing(None, Some((3, [1; 32]))),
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
        anchor_standing("", Some(&first())),
        Standing::Whole,
        "empty"
    );
    assert_eq!(
        anchor_standing("", None),
        Standing::Whole,
        "nothing on either side"
    );
}

#[test]
fn an_anchor_naming_the_newest_server_checkpoint_is_whole() {
    let first = first();
    assert_eq!(
        anchor_standing(&anchored(&first, ""), Some(&first)),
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
        anchor_standing(&anchored(&first, ""), Some(&second())),
        Standing::Whole,
        "the database ahead of its anchor is not a rollback"
    );
}

#[test]
fn an_anchor_past_the_newest_server_checkpoint_is_behind() {
    let second = second();
    assert_eq!(
        anchor_standing(&anchored(&second, ""), Some(&first())),
        Standing::Behind,
        "server.sqlite put back from an older copy"
    );
}

#[test]
fn an_anchor_with_no_server_checkpoint_at_all_is_behind() {
    assert_eq!(
        anchor_standing(&anchored(&first(), ""), None),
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
        anchor_standing(&anchored(&first, ""), Some(&other)),
        Standing::Differs,
        "another history at the same place"
    );
}

#[test]
fn only_the_last_line_of_the_anchor_counts() {
    let (first, second) = (first(), second());
    let text = format!("{}\n{}\n", payload(&first).line(), payload(&second).line());
    assert_eq!(
        anchor_standing(&text, Some(&second)),
        Standing::Whole,
        "the newest line"
    );
    assert_eq!(
        anchor_standing(&text, Some(&first)),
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
        anchor_standing(&text, Some(&first)),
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
            anchor_standing(&anchored(&first, line), Some(&first)),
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
        anchor_standing(&changed, Some(&first)),
        Standing::Differs,
        "the hash is compared"
    );
}
