+++
title = "Lean model of the vCon draft"
description = "A Lean 4 model of the rules of draft-ietf-vcon-vcon-core-05 for an unsigned vCon: what it models, what is proved of it, the vectors it judges, how the reader and the migration are compared with it, and what it does not cover."
weight = 82

[extra]
group = "project"
+++

The directory
[`formal/lean/`](https://github.com/NormB/vcon-server/tree/main/formal/lean)
holds a model of the rules of
[draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/)
for an unsigned vCon, written in [Lean 4](https://lean-lang.org/), with
proofs that Lean checks. It is in the repository from 0.4.27. From 0.5.0 it
also holds the rules on the syntax of Strings, on content and its hash, on
parties and on redaction, and vectors for the migration from 0.4.0.

The model has two uses:

- It states each rule once, as a function from a JSON value to true or
  false, with the section that states it. The proofs say what follows from
  the rules together.
- It is a second reading of the draft, written apart from the Rust reader.
  An executable judges a few thousand small vCons with the model, and a test
  gives the same vCons to the reader and compares the verdicts. A second
  set of vectors compares the migration from 0.4.0.

The model is not the reader, and no proof here is about Rust code. A proof
says that the model has a property. The comparison says where the reader
and the model differ on the vectors.

## What is modelled

A vCon is a JSON value. The model reads an unsigned vCon in syntax version
0.5.0. Each rule has an id: the section and a word. The rules are in two
sets:

- `valid05` is true when the body is in the unsigned form and keeps every
  structural rule: the first table below. The theorems are about this set.
- `validAll` is true when the body also keeps the rules of the second
  table. It is what the oracle judges, and `validAll_valid05` proves that
  it implies `valid05`.

Both are for a reader that supports a given list of extension names.

| Sections of -05 | Rules |
|---|---|
| §6.4 | The form: unsigned by one of six members, signed by `payload` and `signatures`, encrypted by `ciphertext` and `recipients`; exactly one form |
| §4.1.1, §4.1.2, §4.1.5, §4.1.6 | `vcon` is present and is `"0.5.0"`; `uuid` and `created_at` are present and are Strings; `updated_at` is a String |
| §2.5, §4.1.3, §4.1.4 | `extensions` and `critical` are String arrays; every name in `critical` is in `extensions`; a `critical` name the reader does not support is refused |
| §4.1.8, §4.1.9 | `redacted_from` and `amended_from` exclude each other; a Redacted_from Object has `type`; `url` needs `content_hash`; an Amended_from Object has `uuid` or `url` |
| Appendix A.1, §7.3.2 | The names 0.5.0 removed are refused: `redacted`, `amended`, and in a Dialog Object `originator`, `party_history`, `recordings`, `recording_set`, the six transfer members and the types `transfer` and `recording-set`; so is the reserved name `group` |
| §4.1.10 to §4.1.15 | `sessions`, `parties`, `events`, `dialog`, `analysis` and `attachments` are arrays of Objects; a Session Object exists when `dialog` or `events` is not empty |
| §4.2 | A Session Object's `parties`, `originator` and `dialog` are indices in range; a Session_Reference Object has `session`, in range, and `type` |
| §4.3 | An Event Object has `type` and `time`; Tables 2 to 4, cell by cell (M and X); a transfer event's `sessions` is a single index; every index is in range; a `channel-contributors` event refers to a `recording` |
| §4.5 | A Dialog Object is empty or has a String `type`; `parties` has one of its three shapes, in range; Table 5's X cells for `incomplete`; `incomplete` has `disposition` |
| §4.6 | An Attachment Object has `party`, and `dialog` or `session`; each index is in range |
| §4.7 | An Analysis Object has `vendor`; `dialog`, `sessions`, `attachment` and `analysis` are indices in range; none refers to itself |

There are 74 structural rules beside the form.
[`Rules.lean`](https://github.com/NormB/vcon-server/blob/main/formal/lean/VconCore05/Rules.lean)
holds each with the sentence of the draft it comes from.

The second set is 39 rules, from 0.5.0.
[`More.lean`](https://github.com/NormB/vcon-server/blob/main/formal/lean/VconCore05/More.lean)
holds them, and
[`Text.lean`](https://github.com/NormB/vcon-server/blob/main/formal/lean/VconCore05/Text.lean)
the syntax they use:

| Sections of -05 | Rules |
|---|---|
| §2.2, §4.1.5, §4.1.6, §4.2.1, §4.3.2, §4.5.2, §4.6.2, §4.5.12 | A Date is an RFC 3339 `date-time`: `created_at`, `updated_at`, the `start` of a session, a dialog and an attachment, the `time` of an event, and the `start` and `end` of a redacted segment |
| §4.1.2 | `uuid` has the text form of a UUID |
| §2.2, §2.4 | A `mediatype` is a type, a slash and a subtype; a `content_hash` is one token or an array of tokens, each an algorithm, a hyphen and base64url text; a `url` starts with `https://` and has a host; an Object with `url` has `content_hash` |
| §2.3 | An Object with a `body` has `encoding`; a body under `base64url` is base64url text, and one under `none` is a String |
| §2.4.2 | A `content_hash` beside an inline body and no `url` is the SHA-512 digest of that body's bytes |
| §4.1.3 | A dialog type, a disposition, an event type, a Session_Reference type or an encoding that the draft does not define needs an entry in `extensions` |
| §4.1.7, §4.2, §4.3.8, §4.5, §4.6, §4.7 | The members that are Strings are Strings; a `duration` is a number that is not negative; a session's `session_id` is a SessionId Object |
| §4.3.6 | An event's `channel` is below the number of channels of its recording |
| §4.4 | The twelve String members of a Party Object; `did` is a DID; a `civicaddress` is an object of Strings with no upper-case name |
| §4.5.5, §4.6.6 | An inline dialog or attachment has `mediatype` |
| §4.5.9 | A dialog's `session_id` follows the shape of its `parties` |
| §4.1.16, §4.8, §4.5.12 | `redacted_strings` is an array of Objects, each with a `ref` from 1 to 99999 that no other has; a redacted segment has `start` and `end`, and its `parties` are in range |

The model computes SHA-512 itself, from FIPS 180-4, and the reader agrees
with it on every vector that holds a hash.

### Where the draft is unclear

The model takes the stricter reading and says so at the rule. These are the
readings:

- **The form.** §6.4 does not say what a body with the markers of two forms
  is. The model calls it ambiguous and refuses it. A body with `uuid` and
  none of the six unsigned markers has no form.
- **`vcon`.** §4.1.1 gives the member no "(optional)" mark, and §2.2 makes
  an unmarked member mandatory. The member is also deprecated, and the
  informative schema does not require it. The model requires it.
- **Removed names.** A member or a dialog type that 0.5.0 removed marks
  0.4.0 syntax. The model refuses it in a 0.5.0 vCon instead of ignoring it
  as an unknown member.
- **`group`.** §7.3.2 reserves the name and no section defines it. -05
  states no exclusion rule for it. The model refuses the member.
- **Event Object members.** §4.3.8 to §4.3.11 forbid `button`, `transferee`,
  `transfer_target` and `consultation` "in other Event Object types",
  without the words "defined in this document" that §4.3.3 to §4.3.7 use.
  The model forbids them in extension types too.
- **`target_session`.** The text of §4.3.12 is cut short. The model follows
  Table 3.
- **Redacted_from `type`, Session_Reference `type`.** Neither has an
  "(optional)" mark. The model requires both.
- **Amended_from `uuid`.** "optional if external reference provided" is read
  as: required unless `url` is present.
- **A Session Object for attachments alone.** The draft's "TODO" is not
  text. The model does not require one.
- **A Date.** The note of RFC 3339 §5.6 lets a space stand for the `T`; the
  grammar does not. The model follows the grammar. A second of 60 is taken
  where §5.7 puts a leap second: at 23:59 UTC on the last day of a month.
- **A DID.** §4.4.6 asks for "a valid DID URI". The model reads a DID of
  DID Core §3.1, and refuses a DID URL with a path, a query or a fragment.
- **A hash beside an inline body.** §2.2 and §2.4.2 define `content_hash`
  for the file at a `url`. Beside a body and no `url` it can be the hash of
  that body only, so the model holds it to be. A `json` body has no bytes
  the draft names, and its hash is not compared.
- **A dialog's `session_id`.** "MUST correlate to the array structure" of
  `parties` (§4.5.9) is read entry for entry.
- **A `ref`.** "uniquely identifies" (§4.1.16) is read as: no two entries of
  `redacted_strings` have one `ref`.
- **A value of an extension.** §4.1.3 asks `extensions` to name every
  extension that defines a value in use. Which extension defines a value
  cannot be told from the vCon, so the model asks for at least one name.

## What is proved

`lake build` checks every proof. The last module it builds,
[`Audit.lean`](https://github.com/NormB/vcon-server/blob/main/formal/lean/VconCore05/Audit.lean),
fails the build when any declaration rests on `sorry`, on `native_decide`
or on an axiom other than the three of Lean's core (`propext`, `Quot.sound`,
`Classical.choice`), and when a theorem named below is missing.

| Theorem | What it says |
|---|---|
| `classify_total`, `classify_unique` | Every body is in one form, in none, or ambiguous; the classifier never returns two forms |
| `classify_one_iff`, `classify_one_exclusive` | A body is in a form exactly when it has that form's markers and no other form's |
| `classify_none_iff`, `classify_ambiguous_iff` | No form means no marker; ambiguous means the markers of two forms |
| `valid05_iff_holds`, `valid05_iff_rules` | `valid05` holds exactly when the body is unsigned and every rule holds: it implies each rule, and the rules together imply it |
| `violations_nil_iff`, `firstViolation_none_iff`, `firstViolation_eq_head`, `valid05_iff_no_violation` | The oracle's list of broken rules is empty exactly when the vCon is valid, and its first broken rule is the head of that list |
| `valid05_no_dangling` | In a valid vCon every index member the model reads points at an element that exists: 20 kinds of reference, from sessions, events, dialogs, attachments and analyses |
| `valid05_session_exists` | A valid vCon with a dialog or an event has a Session Object |
| `valid05_attachment_anchored` | In a valid vCon every attachment names a party and a dialog or a session, and each exists |
| `valid05_no_self_analysis` | In a valid vCon no analysis lists its own index in `analysis` |
| `valid05_contributors_recording` | In a valid vCon the dialog of a `channel-contributors` event exists and is a `recording` |
| `valid05_congr`, `valid05_set_unknown`, `valid05_erase_unknown`, `valid05_add_unknown` | The verdict depends on 21 top-level names only: setting or removing any other member changes nothing, so an unknown member keeps a valid vCon valid |
| `valid05_mono_supported`, `valid05_no_critical` | A reader that supports more extensions accepts everything a reader that supports fewer accepts; with no `critical` the supported list does not matter |
| `validAll_iff`, `validAll_valid05`, `validAll_iff_no_violation`, `violationsAll_nil_iff` | `validAll` holds exactly when the body is unsigned and every rule of both sets holds; it implies `valid05`, so each theorem above holds for a vCon that keeps every rule; the oracle's list is empty exactly then |
| `mem_allRules_of_mem_rules`, `mem_allRules_of_extra` | Every structural rule, and every rule of the second set, is one of the rules the oracle judges by |
| `noDup_spec` | The check on `ref` values holds only for a list with no value twice |
| `migrate_valid` | Migrating a 0.4.0 unsigned vCon that keeps the 0.4.0 rules and is in the migration's domain yields a 0.5.0 vCon that keeps the structural rules |
| `migrate_needs_transfer_start` | Outside that domain it need not: see below |

### Migration from 0.4.0

[`Migrate.lean`](https://github.com/NormB/vcon-server/blob/main/formal/lean/VconCore05/Migrate.lean)
defines `migrate`, a function from a 0.4.0 unsigned vCon to a 0.5.0 one
that follows Appendix A.1 of -05 item by item.
[`vcon-server convert`](@/docs/command-line.md#convert-a-0-4-0-vcon) and
the `vcon` library's `vcon::migrate::to_0_5_0` do what this function
states, and refuse a vCon outside its domain. The command then sets
`updated_at` to the time it runs, which the function and the model do not.

Appendix A.1 leaves choices open. The model takes these:

- Session 0 references every Dialog Object (item 2). Session `i + 1` is the
  Session Object of Dialog Object `i`, which items 3, 4 and 6 speak of. It
  takes that dialog's `originator` (item 5) and all of its 0.4.0 `parties`.
- A `transfer` dialog becomes `consultation-start` and
  `consultative-transfer` when it has `transfer_target`, `target_dialog`
  and `consultation`; `blind-transfer` when it has the first two; and
  `transfer-abandoned` otherwise. A.1 does not say which types to write.
  The dialog's `start` is the `time` of each.
- A `party_history` entry keeps `button` only for `keydown` and `keyup`,
  since §4.3.8 forbids it elsewhere.
- Every name in `critical` is added to `extensions` (item 12).

**Finding: A.1 does not always yield a valid 0.5.0 vCon.** -04 makes
`start` optional for a `transfer` dialog and asks for `transferor`,
`transferee` and `original` with a SHOULD. -05 makes `time`, `party`,
`transferee` and `sessions` mandatory in every transfer event. A `transfer`
dialog without one of the four has no valid image.
`migrate_needs_transfer_start` proves it for one such vCon: it keeps the
0.4.0 rules, and its migration breaks rule `4.3.2-time`. `convert` refuses
such a vCon and names the dialog and the member it lacks.

The domain of `migrate_valid` is `migratable`: every `transfer` dialog has
those four members, and the vCon does not use a name that only 0.5.0
defines (`redacted_from`, `amended_from`, `group`, a dialog's
`redacted_segments`, an attachment's `session`, an analysis's `sessions` or
`analysis`) as an unknown member.

`valid04` holds only the 0.4.0 rules the migration needs. It is not a model
of -04. `migrate_valid` is about the structural rules: a 0.4.0 vCon with a
date that is no date keeps `valid04`, and its migration breaks a rule of
the second set.

From 0.5.0, `lake exe oracle migrate` prints
[`formal/lean/vectors/migrate.jsonl`](https://github.com/NormB/vcon-server/blob/main/formal/lean/vectors/migrate.jsonl):
six valid 0.4.0 vCons and every vCon one edit away from one of them, and a
blind transfer and an abandoned transfer as they are, each
with what `migrate` makes of it. A test gives each to
`vcon::migrate::to_0_5_0`:

- Where the Rust migration writes a vCon, it is the model's, member for
  member, and the model holds it valid by every rule of both sets.
- The Rust migration may refuse a vCon the model migrates, for one of four
  listed reasons: the reader holds a 0.4.0 vCon to every rule of 0.4.0; the
  migration takes only the dialog types 0.4.0 defines; it refuses a
  top-level `sessions` or `events`, which the model writes over; and it
  refuses a member 0.4.0 does not define in a vCon that lists no extension.
- It never writes a vCon the reader refuses.

About 720 of the 1,678 vectors are migrated, each to the model's vCon.

## The vectors and the comparison with the reader

`lake exe oracle` prints
[`formal/lean/vectors/core-05.jsonl`](https://github.com/NormB/vcon-server/blob/main/formal/lean/vectors/core-05.jsonl):
a header line, then one line for each vector with the vCon, its form, the
model's verdict and the ids of the rules it breaks. The header gives the
number of vectors. The set is bounded and small on purpose:

- every subset of the four pair names of §6.4, beside no unsigned marker,
  each one and all six, and every subset of the six unsigned markers;
- every pairing of five values of `extensions` with five of `critical`;
- for each of the 13 event types of §4.3.1 and one extension type, a valid
  Event Object and that object with each of the ten parameters of Tables 2
  to 4 added or removed;
- twelve valid vCons, and every vCon one edit away from one of them: a
  member removed, a member's value replaced with one of nine values of other
  types and ranges, one of 54 member names added to an object, or an array
  made one element shorter or longer;
- Strings that are and are not a Date, a UUID, a media type, a content
  hash, an HTTPS URL and a DID; inline bodies with the right and the wrong
  hash; `session_id` values against the `parties` beside them;
  `redacted_strings` at and past the bounds of `ref`; and values of an
  extension with and without an entry in `extensions`.

No vector has more than four parties, sessions or dialogs, and only six
have four. Every rule is
the first broken rule of at least one vector. Release 0.4.27 has six valid
vCons and no vectors of the last kind: about 3,500 vectors where 0.5.0 has
about 6,900.

The test
[`crates/vcon/tests/lean_oracle.rs`](https://github.com/NormB/vcon-server/blob/main/crates/vcon/tests/lean_oracle.rs)
gives each vector to the reader and compares. The reader states its rules
in `vcon::rules`, under the model's ids, and the test holds the two to the
same answer in three ways:

- The reader's rules of 0.5.0 that have a model id are the model's 113, in
  the model's order.
- For each unsigned vector, `vcon::rules::violations` names, of those 113,
  exactly the rules the model says the vector breaks.
- `vcon::read::inspect` tells the form the model tells, takes each vector
  that breaks no rule and refuses each that breaks one.

So the reader of 0.5.0 checks all 113 rules, and the three differences of
form are gone: `sessions` and `events` mark the unsigned form, `uuid` alone
does not, and a body with the members of more than one form is refused.
Release 0.4.27 checks five of the rules, and its model has the 74
structural rules only.

The test's table `DISAGREEMENTS` lists what is left, each with the reason,
and the test fails when the two differ on anything the table does not
list:

- **Nine rules the reader has and the model does not.** Two are on
  `must_support`, the name `critical` had before 0.4.0: that it is an array
  of Strings, and that the reader supports every extension it names. -05
  has no such member, so the model does not read it. The reader reads it as
  `critical` on purpose, which is stricter than the draft. Two are rules on
  the characters of a name, which the model leaves to the reader: an
  extension name is a token (`4.1.3-names`), and a member no draft defines
  has no upper-case letter in its name (`2.5-member-name`). One reads the
  bytes of content, which the model does not hold: the channels of a
  recording, counted from the header of its inline body
  (`4.5.4-channels`). Four are not stated in the
  model yet, from release 0.6.0, because its proof that the migration keeps
  every rule would have to cover them: a consultative call's placeholder
  dialog (`4.5-consultation`), an attachment's `start` (`4.6.2-start`), an
  analysis's `type` (`4.7.1-type`), and a member no draft defines listed in
  `extensions` (`4.1.3-members`). The test checks that the table lists
  exactly these rules.

From release 0.6.0 `inspect` refuses a vCon with no `vcon` member, as the
model does (`4.1.1-present`), unless the caller relaxes that rule; 0.5.0
took such a vCon when it kept the rest of the rules of either draft.

CI builds the model, runs the oracle again and fails when its output is not
the committed file byte for byte.

## What the model does not cover

- **The signed and encrypted forms** beyond their markers: nothing of JWS
  or JWE, no header parameter, no algorithm, no signature and no
  decryption (§6.2, §6.3). The oracle gives such a body no verdict.
- **Cryptography and hashes other than SHA-512**: a `content_hash` of
  another algorithm is held to the syntax and not compared. The file at a
  `url` is not fetched, so its hash is not compared.
- **Fractions**: numbers are integers. A `duration` is a number that is not
  negative, and an UnsignedFloat with a fraction is not written.
- **What a file holds**: the bytes of a recording, and whether a body is of
  its `mediatype`.
- **`__REDACTED_REF_` placeholders inside Strings** (§4.1.16): a reference
  without an entry is text, and the draft refuses no vCon for one.
- **Which names are defined**: the model keeps every member, and does not
  tell a member an extension defines from one the draft defines. The values
  of §4.1.3 are the exception.
- **Extensions' own rules**: the model knows an extension by its name in
  `extensions` and `critical` only. An Event Object or a Dialog Object of a
  type the draft does not define is checked for `type` and `time` and the
  rules that hold for every type.
- **Every SHOULD.** The model holds the MUSTs, and the types the draft gives
  each member.
- **gzip, JSON text, duplicate member names and depth**: the model starts
  from a parsed value, and a lookup takes the first member of a name.

## Building it

Install [elan](https://github.com/leanprover/elan); `formal/lean/lean-toolchain`
names the Lean version, and CI pins the same version by sha256.

```sh
cd formal/lean
lake build                                # check every proof
lake exe oracle > vectors/core-05.jsonl   # write the vectors again
lake exe oracle migrate > vectors/migrate.jsonl
```

After a change to the rules or to the generator, write the vectors again
and run the comparison:

```sh
scripts/nextest.sh run -p vcon --test lean_oracle
```

The model needs no library beyond Lean's own, and builds in under a minute.
