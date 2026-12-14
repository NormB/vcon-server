// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The leaf, the tree hash and the frontier. The pinned bytes and hashes
//! were computed by a separate program written from the design's
//! description of the form (Python's hashlib and struct), not from this
//! code, so a test here holds the form, not what the code happens to do.

use aws_lc_rs::digest::{SHA256, digest};

use super::{
    Check, Decimal, Detail, Frontier, Hash, LEAF_FORM, LEAF_FORM_DETAIL, LEAF_FORM_FINGERPRINT,
    Log, Record, Signer, empty_root, leaf_bytes, leaf_hash, leaf_input, legacy_digest, node_hash,
    tree_hash,
};
use crate::ids::TenantId;

const TENANT: TenantId = TenantId([0x11; 16]);

fn unhex(text: &str) -> Vec<u8> {
    assert!(
        text.len().is_multiple_of(2),
        "hex text of even length: {text}"
    );
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex digits"))
        .collect()
}

fn hash(text: &str) -> Hash {
    unhex(text).try_into().expect("32 bytes")
}

fn sha256(bytes: &[u8]) -> Hash {
    digest(&SHA256, bytes)
        .as_ref()
        .try_into()
        .expect("32 bytes")
}

/// A read of a version, at place 5 of the tenant's log.
const READ: Record<'static> = Record {
    at: "2026-10-23T12:34:56.789Z",
    actor: "cli",
    action: "read",
    target: Some("urn:uuid:0198a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b"),
    version: Some("0198a1b2c3d47e5f8a9b0c1d2e3f4a5b"),
    status: Some(200),
    counted: false,
    count: 1,
    closes: None,
    detail: Detail::NONE,
};

/// A counted record of failed authentications, at place 0 of the admin
/// log.
const COUNTED: Record<'static> = Record {
    at: "2026-10-23T12:34:00Z",
    actor: "anonymous",
    action: "auth_failed",
    target: None,
    version: None,
    status: Some(401),
    counted: true,
    count: 17,
    closes: None,
    detail: Detail::NONE,
};

/// The record that closes the counted record at place 2, at place 9.
const CLOSE: Record<'static> = Record {
    at: "2026-10-23T12:37:01Z",
    actor: "server",
    action: "count_closed",
    target: None,
    version: None,
    status: None,
    counted: false,
    count: 17,
    closes: Some(2),
    detail: Detail::NONE,
};

/// A record whose target is not ASCII, at place 3.
const WIDE: Record<'static> = Record {
    at: "2026-10-23T12:34:56Z",
    actor: "cli",
    action: "read",
    target: Some("Zürich € 東京"),
    version: None,
    status: Some(404),
    counted: false,
    count: 1,
    closes: None,
    detail: Detail::NONE,
};

/// The tree hash by RFC 9162 section 2.1.1 written out as recursion: k
/// is the largest power of two smaller than n.
fn recursive(leaves: &[Hash]) -> Hash {
    match leaves.len() {
        0 => sha256(b""),
        1 => leaves[0],
        n => {
            let mut k = 1;
            while k * 2 < n {
                k *= 2;
            }
            let mut node = vec![0x01];
            node.extend_from_slice(&recursive(&leaves[..k]));
            node.extend_from_slice(&recursive(&leaves[k..]));
            sha256(&node)
        }
    }
}

/// Distinct leaves for tree tests.
fn leaves(n: usize) -> Vec<Hash> {
    (0..n).map(|i| sha256(&(i as u64).to_be_bytes())).collect()
}

// Success.

#[test]
fn the_bytes_of_a_read_are_the_pinned_bytes() {
    assert_eq!(
        leaf_bytes(Log::Tenant(TENANT), 5, &READ),
        unhex(
            "76636f6e2d7365727665722f61756469742d6c6561662f310000111111111111111111111111111111110000\
             0000000000050100000018323032362d31302d32335431323a33343a35362e3738395a0100000003636c69\
             010000000472656164010000002d75726e3a757569643a30313938613162322d633364342d376535662d38\
             6139622d30633164326533663461356201000000203031393861316232633364343765356638613962306331\
             643265336634613562010000000332303001000000013001000000013100"
        ),
        "the record bytes of a read follow the form of design section 2.2"
    );
}

#[test]
fn the_leaf_of_a_read_is_the_pinned_hash() {
    assert_eq!(
        leaf_hash(Log::Tenant(TENANT), 5, &READ),
        hash("b048efd1a9bd043bd81775c2ec30805d3382c8238927b3a98a305c217b6937f4"),
        "a leaf is SHA-256(0x00 || record bytes)"
    );
}

#[test]
fn the_leaf_of_a_counted_record_in_the_admin_log_is_the_pinned_hash() {
    assert_eq!(
        leaf_bytes(Log::Admin, 0, &COUNTED),
        unhex(
            "76636f6e2d7365727665722f61756469742d6c6561662f3100010000000000000000000000000000000000\
             000000000000000100000014323032362d31302d32335431323a33343a30305a0100000009616e6f6e796d\
             6f7573010000000b617574685f6661696c65640000010000000334303101000000013101000000013000"
        ),
        "the admin log is kind 1 with a zero id, and a counted record's count is \"0\""
    );
    assert_eq!(
        leaf_hash(Log::Admin, 0, &COUNTED),
        hash("bbeaaf2c20f53e91e451945f80c72ad9d5d9ae75db8464c398d2fccf659beac1"),
        "the pinned leaf of the counted record"
    );
}

#[test]
fn the_leaf_of_a_close_is_the_pinned_hash() {
    assert_eq!(
        leaf_hash(Log::Tenant(TENANT), 9, &CLOSE),
        hash("41c61174a31f92546597f5f842487030494f35ad6a6bf93df8218c49849443f1"),
        "a close holds its count and the place it closes"
    );
}

/// A signer, as a store's record states it.
fn signer(kid: &str, alg: &str, check: Option<Check>) -> Signer {
    Signer {
        kid: kid.to_owned(),
        alg: alg.to_owned(),
        check,
    }
}

/// `READ`, a create of the same version at place 6 or 7 with a signer.
fn create<'a>(signer: &'a Signer) -> Record<'a> {
    Record {
        action: "create",
        status: Some(201),
        detail: Detail {
            purpose: None,
            signer: Some(signer),
            fingerprint: None,
        },
        ..READ
    }
}

#[test]
fn a_read_with_a_purpose_has_the_pinned_bytes_and_leaf() {
    let record = Record {
        detail: Detail {
            purpose: Some("support"),
            signer: None,
            fingerprint: None,
        },
        ..READ
    };
    assert_eq!(
        leaf_bytes(Log::Tenant(TENANT), 5, &record),
        unhex(
            "76636f6e2d7365727665722f61756469742d6c6561662f3200001111111111111111111111111111111100000000\
             00000005010000001832303236\
             2d31302d32335431323a33343a35362e3738395a0100000003636c69010000000472656164010000002d75726e3a\
             757569643a30313938613162322d633364342d376535662d386139622d30633164326533663461356201000000203031393861316232\
             633364343765356638613962306331643265336634613562010000000332303001000000013001000000013100010000000773757070\
             6f7274000000"
        ),
        "version 2 of the form: version 1's fields, then the purpose, and three absent signer fields"
    );
    assert_eq!(
        leaf_hash(Log::Tenant(TENANT), 5, &record),
        hash("7cd1acb8b857eeabeb1c68b0ceaf094bb7b2fce54397c05aae3f441e934f4945"),
        "the pinned leaf, computed apart from this code"
    );
}

#[test]
fn a_create_with_a_verified_signer_has_the_pinned_leaf() {
    let signer = signer("key-1", "ES256", Some(Check::Verified));
    assert_eq!(
        leaf_hash(Log::Tenant(TENANT), 6, &create(&signer)),
        hash("48bd63c105bc784079a3d3bb57406ac8cea35db4ded0779d1a59497e7a2120dd"),
        "the signer's kid, alg and check follow the purpose's absent marker"
    );
}

#[test]
fn a_signer_with_empty_text_and_no_check_has_the_pinned_leaf() {
    let signer = signer("", "none", None);
    assert_eq!(
        leaf_hash(Log::Tenant(TENANT), 7, &create(&signer)),
        hash("2c93055ffe5992eb3261f3b4693eaed9d43e0d1ec526444392a2310501a09276"),
        "an empty kid is present with length 0, and an unchecked signer has no check"
    );
}

#[test]
fn a_record_without_a_detail_is_hashed_under_version_1_and_one_with_it_under_version_2() {
    let plain = leaf_bytes(Log::Tenant(TENANT), 5, &READ);
    assert!(plain.starts_with(LEAF_FORM), "no detail, version 1");
    let with = Record {
        detail: Detail {
            purpose: Some("support"),
            signer: None,
            fingerprint: None,
        },
        ..READ
    };
    let bytes = leaf_bytes(Log::Tenant(TENANT), 5, &with);
    assert!(bytes.starts_with(LEAF_FORM_DETAIL), "a detail, version 2");
    assert_ne!(LEAF_FORM, LEAF_FORM_DETAIL, "the two forms are named apart");
}

#[test]
fn a_change_of_any_member_of_the_detail_changes_the_leaf() {
    let base_signer = signer("key-1", "ES256", Some(Check::Verified));
    let leaf_of = |record: &Record<'_>| leaf_hash(Log::Tenant(TENANT), 5, record);
    let with_purpose = |purpose: Option<&'static str>| Record {
        detail: Detail {
            purpose,
            signer: None,
            fingerprint: None,
        },
        ..READ
    };
    fn signed(signer: &Signer) -> Record<'_> {
        Record {
            detail: Detail {
                purpose: Some("support"),
                signer: Some(signer),
                fingerprint: None,
            },
            ..READ
        }
    }
    let mut leaves = vec![
        ("no detail", leaf_of(&READ)),
        ("a purpose", leaf_of(&with_purpose(Some("support")))),
        ("another purpose", leaf_of(&with_purpose(Some("billing")))),
        ("an empty purpose", leaf_of(&with_purpose(Some("")))),
        ("a signer", leaf_of(&signed(&base_signer))),
        (
            "another kid",
            leaf_of(&signed(&signer("key-2", "ES256", Some(Check::Verified)))),
        ),
        (
            "another alg",
            leaf_of(&signed(&signer("key-1", "ES384", Some(Check::Verified)))),
        ),
        (
            "unverified",
            leaf_of(&signed(&signer("key-1", "ES256", Some(Check::Unverified)))),
        ),
        (
            "no check",
            leaf_of(&signed(&signer("key-1", "ES256", None))),
        ),
    ];
    leaves.sort_by_key(|(_, leaf)| *leaf);
    for pair in leaves.windows(2) {
        assert_ne!(
            pair[0].1, pair[1].1,
            "{} and {} have one leaf",
            pair[0].0, pair[1].0
        );
    }
}

#[test]
fn text_moved_between_the_purpose_and_the_signer_changes_the_leaf() {
    let (first, second) = (signer("c", "d", None), signer("bc", "d", None));
    let one = Record {
        detail: Detail {
            purpose: Some("ab"),
            signer: Some(&first),
            fingerprint: None,
        },
        ..READ
    };
    let other = Record {
        detail: Detail {
            purpose: Some("a"),
            signer: Some(&second),
            fingerprint: None,
        },
        ..READ
    };
    assert_ne!(
        leaf_hash(Log::Tenant(TENANT), 5, &one),
        leaf_hash(Log::Tenant(TENANT), 5, &other),
        "each field is length-prefixed, so the bytes cannot slide"
    );
}

/// A fingerprint as an erasure's record states it.
const FINGERPRINT: &str =
    "0123456789abcdef:00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

/// `READ` made an erasure of party 0, at place 8, with `detail`.
fn erasure(detail: Detail<'_>) -> Record<'_> {
    Record {
        actor: "cli",
        action: "erase_party",
        target: Some("urn:uuid:0198a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b/0"),
        detail,
        ..READ
    }
}

#[test]
fn an_erasure_with_a_fingerprint_has_the_pinned_bytes_and_leaf() {
    let record = erasure(Detail {
        fingerprint: Some(FINGERPRINT),
        ..Detail::NONE
    });
    assert_eq!(
        leaf_bytes(Log::Tenant(TENANT), 8, &record),
        unhex(
            "76636f6e2d7365727665722f61756469742d6c6561662f3300001111111111111111111111111111111100000000\
             000000080100000018323032362d31302d32335431323a33343a35362e3738395a0100000003636c69010000000b\
             65726173655f7061727479010000002f75726e3a757569643a30313938613162322d633364342d376535662d3861\
             39622d3063316432653366346135622f30010000002030313938613162326333643437653566386139623063316432\
             653366346135620100000003323030010000000130010000000131000000000001000000513031323334353637383961\
             62636465663a30303131323233333434353536363737383839396161626263636464656566663030313132323333\
             343435353636373738383939616162626363646465656666"
        ),
        "version 3 of the form: version 2's fields, four of them absent, then the fingerprint"
    );
    assert_eq!(
        leaf_hash(Log::Tenant(TENANT), 8, &record),
        hash("fd797c35e696e0a06f6c8db803a1539aca1fc827df73d96a67582a431f0b2a23"),
        "the pinned leaf, computed apart from this code"
    );
}

#[test]
fn a_fingerprint_with_a_purpose_has_the_pinned_leaf() {
    let record = erasure(Detail {
        purpose: Some("support"),
        fingerprint: Some(FINGERPRINT),
        ..Detail::NONE
    });
    assert_eq!(
        leaf_hash(Log::Tenant(TENANT), 8, &record),
        hash("677cf2a367cba6a73164ef7259ab15bc4de4b758ec3e656a6ca1f310c26a5896"),
        "the purpose keeps its place before the fingerprint"
    );
}

#[test]
fn only_a_record_with_a_fingerprint_is_hashed_under_version_3() {
    let with = erasure(Detail {
        fingerprint: Some(FINGERPRINT),
        ..Detail::NONE
    });
    assert!(
        leaf_bytes(Log::Tenant(TENANT), 8, &with).starts_with(LEAF_FORM_FINGERPRINT),
        "a fingerprint, version 3"
    );
    let purpose = erasure(Detail {
        purpose: Some("support"),
        ..Detail::NONE
    });
    assert!(
        leaf_bytes(Log::Tenant(TENANT), 8, &purpose).starts_with(LEAF_FORM_DETAIL),
        "a purpose and no fingerprint, still version 2"
    );
    assert!(
        leaf_bytes(Log::Tenant(TENANT), 8, &erasure(Detail::NONE)).starts_with(LEAF_FORM),
        "nothing, still version 1"
    );
}

#[test]
fn a_change_of_the_fingerprint_changes_the_leaf() {
    let leaf_of = |fingerprint| {
        leaf_hash(
            Log::Tenant(TENANT),
            8,
            &erasure(Detail {
                fingerprint,
                ..Detail::NONE
            }),
        )
    };
    let other = FINGERPRINT.replace(":00", ":01");
    assert_ne!(
        leaf_of(Some(FINGERPRINT)),
        leaf_of(Some(&other)),
        "another fingerprint, another leaf"
    );
    assert_ne!(
        leaf_of(Some(FINGERPRINT)),
        leaf_of(None),
        "a fingerprint taken off changes the leaf"
    );
    assert_ne!(
        leaf_of(Some("")),
        leaf_of(None),
        "an empty fingerprint is not an absent one"
    );
}

#[test]
fn the_tree_hash_is_rfc_9162s_for_every_size_up_to_33() {
    for n in 0..=33 {
        let leaves = leaves(n);
        assert_eq!(
            tree_hash(&leaves),
            recursive(&leaves),
            "the tree hash of {n} leaves"
        );
    }
}

#[test]
fn a_frontier_folds_to_the_tree_hash_at_every_size_up_to_4096() {
    let leaves = leaves(4096);
    let mut frontier = Frontier::new();
    assert_eq!(frontier.root(), recursive(&[]), "the root of no leaves");
    for (i, leaf) in leaves.iter().enumerate() {
        frontier.push(*leaf);
        assert_eq!(frontier.n(), i as u64 + 1, "the frontier counts its leaves");
        assert_eq!(
            frontier.root(),
            tree_hash(&leaves[..=i]),
            "the root at {}",
            i + 1
        );
    }
}

#[test]
fn a_frontier_made_from_its_parts_goes_on_as_the_whole_one() {
    let leaves = leaves(77);
    let mut whole = Frontier::new();
    for leaf in &leaves[..45] {
        whole.push(*leaf);
    }
    let mut resumed =
        Frontier::from_parts(whole.n(), whole.roots().to_vec()).expect("its own parts make one");
    for leaf in &leaves[45..] {
        whole.push(*leaf);
        resumed.push(*leaf);
    }
    assert_eq!(
        resumed, whole,
        "a frontier resumed from its parts is the same frontier"
    );
    assert_eq!(
        resumed.root(),
        recursive(&leaves),
        "and its root is the tree hash of all 77"
    );
}

#[test]
fn the_legacy_digest_is_the_pinned_hash() {
    assert_eq!(
        legacy_digest(Log::Tenant(TENANT), &[READ, CLOSE]),
        hash("41719e98a2d8d7edc85a7245f3a82bb8ba22ad16a0e7f5fc5b7ed33c1f547f7d"),
        "the digest hashes each record's leaf at its place in seq order"
    );
}

#[test]
fn a_node_is_sha_256_of_0x01_and_its_two_children() {
    let (left, right) = (sha256(b"left"), sha256(b"right"));
    let mut bytes = vec![0x01];
    bytes.extend_from_slice(&left);
    bytes.extend_from_slice(&right);
    assert_eq!(
        node_hash(&left, &right),
        sha256(&bytes),
        "RFC 9162 node hashing"
    );
}

// Failure: every change a record can suffer changes its leaf.

#[test]
fn a_change_of_any_field_changes_the_leaf() {
    let log = Log::Tenant(TENANT);
    let base = leaf_hash(log, 5, &READ);
    let changed = [
        (
            "at",
            Record {
                at: "2026-10-23T12:34:56.788Z",
                ..READ
            },
        ),
        (
            "actor",
            Record {
                actor: "key:01",
                ..READ
            },
        ),
        (
            "action",
            Record {
                action: "delete",
                ..READ
            },
        ),
        (
            "target",
            Record {
                target: Some("urn:uuid:other"),
                ..READ
            },
        ),
        (
            "target absent",
            Record {
                target: None,
                ..READ
            },
        ),
        (
            "version",
            Record {
                version: Some("00"),
                ..READ
            },
        ),
        (
            "version absent",
            Record {
                version: None,
                ..READ
            },
        ),
        (
            "status",
            Record {
                status: Some(404),
                ..READ
            },
        ),
        (
            "status absent",
            Record {
                status: None,
                ..READ
            },
        ),
        (
            "counted",
            Record {
                counted: true,
                ..READ
            },
        ),
        ("count", Record { count: 2, ..READ }),
        (
            "closes",
            Record {
                closes: Some(0),
                ..READ
            },
        ),
    ];
    for (field, record) in changed {
        assert_ne!(
            leaf_hash(log, 5, &record),
            base,
            "a change of {field} changes the leaf"
        );
    }
}

#[test]
fn a_record_moved_to_another_place_has_another_leaf() {
    let log = Log::Tenant(TENANT);
    assert_ne!(
        leaf_hash(log, 5, &READ),
        leaf_hash(log, 6, &READ),
        "the place is in the leaf, so a reordered record does not keep its leaf"
    );
}

#[test]
fn a_record_moved_to_another_tenant_has_another_leaf() {
    assert_ne!(
        leaf_hash(Log::Tenant(TENANT), 5, &READ),
        leaf_hash(Log::Tenant(TenantId([0x12; 16])), 5, &READ),
        "the tenant is in the leaf"
    );
}

#[test]
fn a_record_moved_between_a_tenant_and_the_admin_log_has_another_leaf() {
    assert_ne!(
        leaf_hash(Log::Tenant(TenantId([0; 16])), 0, &COUNTED),
        leaf_hash(Log::Admin, 0, &COUNTED),
        "the kind of log is in the leaf, even for a tenant id of zeros"
    );
}

#[test]
fn bytes_moved_from_one_field_to_the_next_change_the_leaf() {
    let log = Log::Tenant(TENANT);
    let one = Record {
        actor: "ab",
        action: "c",
        ..READ
    };
    let other = Record {
        actor: "a",
        action: "bc",
        ..READ
    };
    assert_ne!(
        leaf_hash(log, 5, &one),
        leaf_hash(log, 5, &other),
        "each field carries its length, so field boundaries are in the leaf"
    );
}

#[test]
fn an_empty_target_and_no_target_have_different_leaves() {
    let log = Log::Tenant(TENANT);
    assert_ne!(
        leaf_hash(
            log,
            5,
            &Record {
                target: Some(""),
                ..READ
            }
        ),
        leaf_hash(
            log,
            5,
            &Record {
                target: None,
                ..READ
            }
        ),
        "absent and empty are told apart"
    );
}

#[test]
fn a_frontier_with_the_wrong_number_of_roots_is_refused() {
    for (n, found) in [(0_u64, 1_usize), (1, 0), (5, 1), (5, 3), (4096, 2)] {
        let err = Frontier::from_parts(n, vec![[7; 32]; found])
            .expect_err("a frontier holds one root per 1 bit of n");
        assert_eq!(err.n, n, "the error names n");
        assert_eq!(
            err.expected,
            n.count_ones(),
            "the error names the roots expected"
        );
        assert_eq!(err.found, found, "the error names the roots found");
    }
}

#[test]
fn a_change_of_one_leaf_changes_every_root_after_it() {
    let mut leaves = leaves(20);
    let before: Vec<Hash> = (8..=20).map(|n| tree_hash(&leaves[..n])).collect();
    leaves[7] = sha256(b"forged");
    for (i, n) in (8..=20).enumerate() {
        assert_ne!(
            tree_hash(&leaves[..n]),
            before[i],
            "the root at {n} covers leaf 7"
        );
    }
}

#[test]
fn the_legacy_digest_depends_on_the_order() {
    let log = Log::Tenant(TENANT);
    assert_ne!(
        legacy_digest(log, &[READ, CLOSE]),
        legacy_digest(log, &[CLOSE, READ]),
        "two legacy records swapped give another digest"
    );
}

// Edge.

#[test]
fn the_root_of_no_leaves_is_sha_256_of_nothing() {
    assert_eq!(
        empty_root(),
        hash("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
        "MTH({{}}) = SHA-256()"
    );
    assert_eq!(tree_hash(&[]), empty_root(), "the tree hash of no leaves");
}

#[test]
fn the_root_of_one_leaf_is_that_leaf() {
    let leaf = sha256(b"one");
    assert_eq!(
        tree_hash(&[leaf]),
        leaf,
        "MTH({{d0}}) is the leaf hash itself"
    );
}

#[test]
fn a_frontier_holds_one_root_per_1_bit_at_the_power_of_two_boundaries() {
    let leaves = leaves(1025);
    let mut frontier = Frontier::new();
    for (i, leaf) in leaves.iter().enumerate() {
        frontier.push(*leaf);
        let n = i as u64 + 1;
        if n.is_power_of_two() || (n - 1).is_power_of_two() || n == 2 {
            assert_eq!(
                frontier.roots().len(),
                n.count_ones() as usize,
                "a frontier of {n} leaves holds popcount(n) roots"
            );
            assert_eq!(
                frontier.root(),
                recursive(&leaves[..i + 1]),
                "the root at {n}"
            );
        }
    }
}

#[test]
fn a_target_that_is_not_ascii_is_hashed_as_utf_8() {
    assert_eq!(
        leaf_hash(Log::Tenant(TENANT), 3, &WIDE),
        hash("7db05d98c5dca4671998d5a27ec455fc8ce1aa37c2fd1c60a9e808b431348136"),
        "the target's UTF-8 bytes, with their byte length"
    );
}

#[test]
fn the_count_of_a_counted_record_is_not_in_its_leaf() {
    let log = Log::Admin;
    assert_eq!(
        leaf_hash(log, 0, &COUNTED),
        leaf_hash(
            log,
            0,
            &Record {
                count: 18_000,
                ..COUNTED
            }
        ),
        "a count that grows after the record is written leaves its leaf as it was"
    );
}

#[test]
fn the_legacy_digest_of_no_records_hashes_the_form_alone() {
    assert_eq!(
        legacy_digest(Log::Tenant(TENANT), &[]),
        sha256(b"vcon-server/audit-legacy/1\0"),
        "no legacy record: the digest of the form's name"
    );
}

#[test]
fn a_target_of_the_largest_length_is_hashed_whole() {
    let long = "x".repeat(65_536);
    let log = Log::Tenant(TENANT);
    let one = leaf_hash(
        log,
        1,
        &Record {
            target: Some(&long),
            ..READ
        },
    );
    let mut longer = long.clone();
    longer.push('x');
    let other = leaf_hash(
        log,
        1,
        &Record {
            target: Some(&longer),
            ..READ
        },
    );
    assert_ne!(
        one, other,
        "one more byte at the end of a long target changes the leaf"
    );
    let bytes = leaf_bytes(
        log,
        1,
        &Record {
            target: Some(&long),
            ..READ
        },
    );
    let at = bytes
        .windows(long.len())
        .position(|w| w == long.as_bytes())
        .expect("the target's bytes are in the record bytes");
    assert_eq!(
        &bytes[at - 4..at],
        &65_536_u32.to_be_bytes(),
        "the length before the target is its byte length, big-endian"
    );
}

// The leaf's input is made in one allocation: every append hashes one.

/// The records the input tests run on: each pinned one, a target of 64
/// KiB, and a record with every number at its largest.
fn inputs(long: &str) -> Vec<(Log, u64, Record<'_>)> {
    vec![
        (Log::Tenant(TENANT), 5, READ),
        (Log::Admin, 0, COUNTED),
        (Log::Tenant(TENANT), 9, CLOSE),
        (Log::Tenant(TENANT), 3, WIDE),
        (
            Log::Tenant(TENANT),
            1,
            Record {
                target: Some(long),
                ..READ
            },
        ),
        (
            Log::Admin,
            u64::MAX,
            Record {
                status: Some(i64::MIN),
                count: i64::MAX,
                closes: Some(u64::MAX),
                ..CLOSE
            },
        ),
    ]
}

#[test]
fn a_leafs_input_is_0x00_then_the_record_bytes() {
    let long = "x".repeat(65_536);
    for (log, n, record) in inputs(&long) {
        let mut expected = vec![0x00];
        expected.extend_from_slice(&leaf_bytes(log, n, &record));
        assert_eq!(
            leaf_input(&[0x00], log, n, &record),
            expected,
            "the input of the leaf at {n} is the prefix, then the record bytes"
        );
    }
}

#[test]
fn a_leafs_input_is_one_allocation_of_its_exact_length() {
    let long = "x".repeat(65_536);
    for (log, n, record) in inputs(&long) {
        let input = leaf_input(&[0x00], log, n, &record);
        assert_eq!(
            input.capacity(),
            input.len(),
            "the input of the leaf at {n} is allocated at its length, never grown"
        );
    }
}

#[test]
fn the_record_bytes_are_one_allocation_of_their_exact_length() {
    let long = "x".repeat(65_536);
    for (log, n, record) in inputs(&long) {
        let bytes = leaf_bytes(log, n, &record);
        assert_eq!(
            bytes.capacity(),
            bytes.len(),
            "the record bytes at {n} are allocated at their length, never grown"
        );
    }
}

#[test]
fn every_leaf_is_sha_256_of_0x00_and_the_record_bytes() {
    let long = "x".repeat(65_536);
    for (log, n, record) in inputs(&long) {
        let mut input = vec![0x00];
        input.extend_from_slice(&leaf_bytes(log, n, &record));
        assert_eq!(
            leaf_hash(log, n, &record),
            sha256(&input),
            "the leaf at {n} is RFC 9162's leaf hash of its record bytes"
        );
    }
}

#[test]
fn a_record_with_every_number_at_its_largest_has_its_numbers_in_decimal() {
    let long = String::new();
    let (log, n, record) = inputs(&long).pop().expect("the largest record");
    let bytes = leaf_bytes(log, n, &record);
    let text = String::from_utf8_lossy(&bytes);
    for number in [i64::MIN.to_string(), "0".to_owned(), u64::MAX.to_string()] {
        assert!(
            text.contains(&number),
            "the record bytes hold {number} in decimal: {text:?}"
        );
    }
    assert_eq!(
        &bytes[LEAF_FORM.len() + 17..LEAF_FORM.len() + 25],
        &u64::MAX.to_be_bytes(),
        "n is 8 bytes, big-endian, after the kind and the id"
    );
}

#[test]
fn a_signed_decimal_is_what_to_string_writes() {
    for value in [
        0,
        1,
        9,
        10,
        -1,
        -9,
        -10,
        200,
        401,
        -401,
        999_999_999,
        i64::from(i32::MIN),
        i64::MAX,
        i64::MIN,
        i64::MIN + 1,
    ] {
        assert_eq!(
            Decimal::of_i64(value).as_bytes(),
            value.to_string().as_bytes(),
            "{value} in decimal"
        );
    }
}

#[test]
fn an_unsigned_decimal_is_what_to_string_writes() {
    for value in [
        0,
        1,
        9,
        10,
        99,
        100,
        u64::from(u32::MAX),
        10_000_000_000_000_000_000,
        u64::MAX - 1,
        u64::MAX,
    ] {
        assert_eq!(
            Decimal::of_u64(value).as_bytes(),
            value.to_string().as_bytes(),
            "{value} in decimal"
        );
    }
}

#[test]
fn every_power_of_ten_and_the_numbers_next_to_it_are_written_in_decimal() {
    let mut power: u64 = 1;
    loop {
        for value in [power - 1, power, power + 1] {
            assert_eq!(
                Decimal::of_u64(value).as_bytes(),
                value.to_string().as_bytes(),
                "{value} in decimal"
            );
            if let Ok(signed) = i64::try_from(value) {
                for value in [signed, -signed] {
                    assert_eq!(
                        Decimal::of_i64(value).as_bytes(),
                        value.to_string().as_bytes(),
                        "{value} in decimal"
                    );
                }
            }
        }
        match power.checked_mul(10) {
            Some(next) => power = next,
            None => break,
        }
    }
}

#[test]
fn an_input_with_no_prefix_is_the_record_bytes() {
    let long = "x".repeat(65_536);
    for (log, n, record) in inputs(&long) {
        assert_eq!(
            leaf_input(&[], log, n, &record),
            leaf_bytes(log, n, &record),
            "with no prefix the input of the leaf at {n} is its record bytes"
        );
    }
}
