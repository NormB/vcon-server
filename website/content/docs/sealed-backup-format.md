+++
title = "The sealed backup format"
description = "Every byte of a sealed backup, version 1, for another program that reads or writes one: the header, the encrypted chunks, the records, the signed statement, the checks a reader makes, and test vectors."
weight = 73

[extra]
group = "reference"
+++

This page describes the file that
[`vcon-server backup`](@/docs/sealed-backups.md) writes when it seals a
backup, exactly enough to write a program that reads one. Such a program is
[`scripts/read_sealed_backup.py`](https://github.com/NormB/vcon-server/blob/main/scripts/read_sealed_backup.py):
it shares no code with the server, and CI opens the same backup with both.

The algorithms are those of FIPS 203 (ML-KEM-1024), SP 800-56A (ECDH with
P-384), SP 800-56C and SP 800-108 (key derivation), SP 800-38D
(AES-256-GCM), FIPS 204 (ML-DSA-87) and FIPS 180-4 (SHA-384). No FIPS 140-3
validation is claimed. A change to anything on this page is a new version,
and a reader refuses a version it does not know.

Integers are unsigned and big-endian. A reader checks every length against its bound before it takes memory, and uses the bytes it read, never JSON written out again, as input of a signature, a hash or associated data. `‖` joins bytes. `L("x")` is the ASCII text `"vcon-server sealed-backup/1 x"`, without the quotes, followed by one zero byte. H is SHA-384, HMAC is HMAC-SHA-384.

## Stream

| Part | Bytes |
|---|---|
| core | `VCONSEAL` ‖ version u16 = 1 ‖ suite u16 = 1 ‖ backup id 16 ‖ series id 16 ‖ number u64 ‖ signer id 48 ‖ n u8, 1 to 16 ‖ n recipients |
| recipient | recipient id 48 ‖ c1 1568 ‖ c2 97 ‖ nonce 12 ‖ wrapped CEK 32 ‖ tag 16 (1,773 bytes). Ids are distinct |
| header | core ‖ key check 48 ‖ header signature 4627 |
| chunk | last u8, 0 or 1 ‖ length u32 ‖ nonce 12 ‖ ciphertext ‖ tag 16 |
| end | header, the same bytes ‖ statement length u32, at most 65,536 ‖ statement ‖ statement signature 4627 ‖ `VCONSEND` ‖ header length u32 ‖ statement length u32, then end of file |

`stream = header ‖ chunk 0 ‖ … ‖ chunk m−1 ‖ end`, m from 1 to 2^32 − 1. Only chunk m−1 has last = 1.
Sizes: core 101 + 1,773n, header 4,776 + 1,773n (at most 33,144). A chunk's `length` is the length of its plaintext, the 4 bytes of the offset included: exactly 1,048,576 unless last = 1, then 5 to 1,048,576. A full chunk is 1,048,609 bytes in the stream.
The footer's two lengths equal the lengths read, and the header length equals 4,776 + 1,773n.

## Keys

A text in quotes stands for its ASCII bytes, without the quotes.

| Value | Definition |
|---|---|
| recipient id | H(`"vcon-server seal-public-key/1"` ‖ 0 ‖ ek 1568 ‖ p 97); p is the uncompressed P-384 point |
| signer id | H(`"vcon-server signing-public-key/1"` ‖ 0 ‖ ML-DSA-87 public key 2592) |
| K1 (32), c1 | ML-KEM-1024.Encaps(ek) |
| K2 (48) | x-coordinate of ECDH(ephemeral, p), always 48 bytes, leading zeros kept; c2 = ephemeral public point, uncompressed. p and c2 are 97 bytes and begin with 0x04: other encodings are refused before the library sees them |
| FixedInfo | L("key wrap, AES-256-GCM") ‖ version u16 ‖ suite u16 ‖ backup id ‖ c1 ‖ c2 ‖ ek ‖ p ‖ 256 as u32 |
| KEK (32) | first 32 bytes of HMAC(128 zero bytes, 1 as u32 ‖ K1 ‖ K2 ‖ FixedInfo) — SP 800-56C r2 one-step, option 2 |
| wrapped CEK | AES-256-GCM(KEK, random nonce, CEK, aad = L("wrap") ‖ backup id ‖ recipient id) |
| chunk key (32) | first 32 bytes of HMAC(CEK, 1 as u32 ‖ L("chunks") ‖ H(core) ‖ 256 as u32) — SP 800-108 r1, counter mode; the zero that ends L is its separator |
| key check (48) | HMAC(CEK, 1 as u32 ‖ L("key check") ‖ H(core) ‖ 384 as u32), a second call; compared in constant time. ML-KEM does not fail for a wrong private key, it gives another secret: a wrap that does not open and a key check that differs are reported as the same error |
| chunk | AES-256-GCM(chunk key, random nonce, plaintext, aad = L("chunk") ‖ chunk number u64 ‖ last u8 ‖ length u32) |
| header signature | ML-DSA-87, empty context, over L("header") ‖ H(core) ‖ key check |
| statement signature | ML-DSA-87, empty context, over L("statement") ‖ statement bytes |

## Chunk plaintext and records

`offset u32 ‖ record bytes`. Offset counts from the start of the plaintext to the first byte of the first record that begins in this chunk (at least 4 and less than the length); `0xffffffff` when none begins. It is used only after the chunk's tag has passed. The record bytes of all chunks, joined, are:

| Record | Bytes |
|---|---|
| file | 1 ‖ path length u16 ‖ path ‖ blocks ‖ 0 as u32 ‖ size u64 ‖ H(content); block = length u32, 1 to 1,048,576 ‖ bytes |
| dropped file | 2 ‖ path length u16 ‖ path |
| dropped tenant | 4 ‖ path length u16 ‖ path `tenants/<id>` |
| manifest | 3 ‖ length u32, at most 65,536 ‖ JSON; the last record, nothing follows |

`size` equals the sum of the blocks. A reader compares each offset with where it finds the record and refuses a difference, also an offset where no record begins: salvage must lead to the same records.

**Paths.** 1 to 512 bytes; parts of `[A-Za-z0-9._-]`, 1 to 255 bytes each, joined by `/`; no part is `.` or `..`.

**Order and `dropped`**, the same for every kind of backup and checked in every mode, so that a rehearsal refuses what a restore refuses:

- A file `tenants/<id>/…` is a tenant's file; `<id>` is any one part. The files of one tenant form one group. A group ends when another tenant's file, or a file outside every tenant, comes, or the tenant is dropped. It never opens again.
- Files outside every tenant come in strictly ascending order of their path's bytes. None is `tenants` or directly in `tenants/`.
- Within a group no path is sent twice, also not after it was dropped, and no file's path is a directory of another's: `a` is a directory of `a/b`, not of `ab`. The same holds for the files outside.
- A dropped file is one of the open group, sent and not yet dropped. Files outside tenants are never dropped.
- A dropped tenant is one whose group was opened, now or earlier, and not dropped before. It takes back every file of the group; nothing of it follows.
- In a `data-directory` backup every group comes before the files outside (`registry.key`, `server.sqlite`).

A checker therefore keeps 16 bytes per file of the largest group, one entry per tenant, and one path.

**List hash:** H over the bytes of each `file` record without its blocks and the zero after them, and of each `dropped` record, in order.

## JSON

The statement and the manifest are each one JSON object in UTF-8. A reader reads `format` first and refuses another format by name; then it refuses an unknown, missing or repeated member. Members may come in any order.

| Form | Rule |
|---|---|
| id, hash | Lower-case hex, exactly 32 digits (16 bytes) or 96 (48 bytes) |
| integer | 0 to 2^53 − 1, no sign, fraction or exponent |
| time | UTC, `YYYY-MM-DDTHH:MM:SSZ`, whole seconds, nothing else |
| text | 1 to 1,024 bytes, printable ASCII |
| none | `null`; the member is always there |

| `place` | Type | Rule |
|---|---|---|
| `backup`, `series` | 32 hex | As in the core |
| `number` | integer from 1 | As in the core |
| `signer` | 96 hex | As in the core |
| `previous` | null or {`number`: integer, `statement`: 96 hex} | The finished backup before it: a lower number, and H of that statement's bytes |
| `claimed_at` | time | When the backup began, by the server's clock. No check relies on it |

| Statement | Type | Rule |
|---|---|---|
| `format` | `vcon-server.backup-statement/1` | |
| `place` | see above | |
| `history` | `first`, `continues` or `log-behind` | `first` exactly when `previous` is null. `log-behind`: the server was restored, or stopped before its log named the backup before |
| `root` | null, or see below | null exactly for the kind `files` |
| `recipients` | list of 96 hex | The core's ids, in its order |
| `chunks` | integer from 1 | m |
| `sealed_bytes`, `sealed_sha384` | integer, 96 hex | Length and H of header, chunks and the header's second copy |

| `root` | Type | Rule |
|---|---|---|
| `backend` | `file`, `openbao-transit` or `vault-transit` | |
| `key` | text | `file`: 16 hex digits, the first 8 bytes of the SHA-256 of the master key. Transit: the key's name |
| `mount` | null (`file`) or text | The engine's mount |
| `versions` | list of integers from 1, ascending, distinct | Every version that wrapped a key in the backup; empty for `file`, else not empty |

| Manifest | Type | Rule |
|---|---|---|
| `format` | `vcon-server.backup-manifest/1` | |
| `place` | see above | Every member equal to the statement's |
| `server_version` | text | |
| `kind` | `data-directory` or `files` | |
| `source_end` | `files`, `program-succeeded` or `not-checked` | `files` for a data directory. `not-checked`: standard input, which ends the same when its program fails |
| `data` | null (`files`), or {`catalog_version`: integer, `transit_address`: null or text, `tenants`: integer, `versions`: integer, `objects_from`: null or text} | `tenants` and `versions` count what the backup keeps |
| `files`, `bytes` | integer | Every `file` record, those dropped later included: a reader can count them without keeping sizes |
| `dropped` | integer | Records of kinds 2 and 4 |
| `list_sha384` | 96 hex | The list hash |

## Order of a reader

1. Core: bounds, version, suite. 2. Signer id known, header signature. 3. Own recipient: unwrap; key check. 4. Chunks and records. 5. Header copy equal; statement signature, counts and hash; footer; end of file. 6. Manifest against totals and statement. 7. Only then publish.
Without a private key: 1, 2, 5, with the chunks read for framing and hash.
`--unknown-signer`: the stream holds only the hash of the signer's public key, so **neither signature can be checked**. Both are reported `not checked`, every other step runs, and the origin is reported as not proven.
Salvage, regular files only: of the two headers it uses one whose signature verifies; if both verify and differ, it stops and reports two backups joined; if neither verifies there is nothing to salvage, since every key depends on the core. Then each chunk at its computed place; after a lost chunk on at the next offset. A file counts only if all of it and its hash were read. `dropped` is applied where seen. Files that no recovered catalog names cannot be found here, because the catalogs need the root key: `check --restored` reports them. Unless every strict check passes, the report says: **contents not proven to be the signer's; any recipient could have made them.**
A dishonest recipient can also send millions of empty files: free inodes are checked while restoring.
Bytes after the footer are refused with a message of their own, because some tape tools pad.

## Key files

Each is one JSON object, under the rules above. Bytes are in base64 with padding.

| `format` | Members |
|---|---|
| `vcon-server.seal-public-key/1` | `id`, `ml_kem_1024` (ek, 1,568 bytes), `p384` (p, 97 bytes) |
| `vcon-server.seal-private-key/1` | `id`, `passphrase` (null, or {`pbkdf2_sha512_rounds`, `salt`: 64 hex}), `key` |
| `vcon-server.signing-public-key/1` | `id`, `ml_dsa_87` (2,592 bytes) |
| `vcon-server.signing-private-key/1` | `id`, `passphrase` (null), `key` (the 32-byte seed of FIPS 204) |
| `vcon-server.backup-receipt/1` | `statement` (its text, byte for byte), `signature` (4,627 bytes) |

A private seal key is the ML-KEM-1024 decapsulation key in FIPS 203's expanded form (3,168 bytes; it holds ek from byte 1,536 on), then the P-384 private number (48 bytes). With a passphrase, `key` is nonce 12 ‖ ciphertext ‖ tag 16 of AES-256-GCM. Its key is PBKDF2-HMAC-SHA-512 of the passphrase's bytes with `salt` and the rounds, 210,000 to 10,000,000. Its associated data is the `format` text ‖ 0 ‖ id ‖ rounds u32 ‖ salt. A reader derives both public halves from the private key and refuses a file whose `id` is not theirs.

## Test vectors

[crates/vcon-server/tests/data/sealed-backup](https://github.com/NormB/vcon-server/tree/main/crates/vcon-server/tests/data/sealed-backup) holds a backup, `backup.sealed`, the key files that open and verify it, and `vectors.json`: K1, K2, FixedInfo, KEK, CEK, H(core), the key check, the chunk key, and the first chunk's nonce, associated data and the SHA-384 of its plaintext, in hex. The keys protect test data only.
