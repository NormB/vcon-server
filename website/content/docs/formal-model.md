+++
title = "Lean model of the vCon draft"
description = "A Lean 4 model of the structural rules of draft-ietf-vcon-vcon-core-05: what it models, what is proved of it, the vectors it judges, how the reader is compared with it, and what it does not cover."
weight = 77

[extra]
group = "project"
+++

The directory
[`formal/lean/`](https://github.com/NormB/vcon-server/tree/main/formal/lean)
holds a model of the structural rules of
[draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/)
written in [Lean 4](https://lean-lang.org/), with proofs that Lean checks.
It is in the repository from 0.4.27.

The model has two uses:

- It states each rule once, as a function from a JSON value to true or
  false, with the section that states it. The proofs say what follows from
  the rules together.
- It is a second reading of the draft, written apart from the Rust reader.
  An executable judges a few thousand small vCons with the model, and a test
  gives the same vCons to the reader and compares the verdicts.

The model is not the reader, and no proof here is about Rust code. A proof
says that the model has a property. The comparison says where the reader
and the model differ on the vectors.

## What is modelled

A vCon is a JSON value. The model reads an unsigned vCon in syntax version
0.5.0. `valid05` is true when the body is in the unsigned form and keeps
every rule below, for a reader that supports a given list of extension
names. Each rule has an id: the section and a word.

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

There are 74 rules beside the form.
[`Rules.lean`](https://github.com/NormB/vcon-server/blob/main/formal/lean/VconCore05/Rules.lean)
holds each with the sentence of the draft it comes from.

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
| `migrate_valid` | Migrating a 0.4.0 unsigned vCon that keeps the 0.4.0 rules and is in the migration's domain yields a valid 0.5.0 vCon |
| `migrate_needs_transfer_start` | Outside that domain it need not: see below |

### Migration from 0.4.0

[`Migrate.lean`](https://github.com/NormB/vcon-server/blob/main/formal/lean/VconCore05/Migrate.lean)
defines `migrate`, a function from a 0.4.0 unsigned vCon to a 0.5.0 one
that follows Appendix A.1 of -05 item by item.
[`vcon-server convert`](@/docs/command-line.md#convert-a-0-4-0-vcon) and
the `vcon` library's `vcon::migrate::to_0_5_0` do what this function
states, and refuse a vCon outside its domain.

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
of -04.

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
- six valid vCons, and every vCon one edit away from one of them: a member
  removed, a member's value replaced with one of nine values of other types
  and ranges, one of 50 member names added to an object, or an array made
  one element shorter or longer.

No vector has more than three parties, sessions or dialogs. Every rule is
the first broken rule of at least one vector.

The test
[`crates/vcon/tests/lean_oracle.rs`](https://github.com/NormB/vcon-server/blob/main/crates/vcon/tests/lean_oracle.rs)
gives each vector to the reader and compares. The reader states its rules
in `vcon::rules`, under the model's ids, and the test holds the two to the
same answer in three ways:

- The reader's rules of 0.5.0 that have a model id are the model's 74, in
  the model's order.
- For each unsigned vector, `vcon::rules::violations` names, of those 74,
  exactly the rules the model says the vector breaks.
- `vcon::read::inspect` tells the form the model tells, takes each vector
  that breaks no rule and refuses each that breaks one.

So the reader on `main` checks all 74 rules, and the three differences of
form are gone: `sessions` and `events` mark the unsigned form, `uuid` alone
does not, and a body with the members of more than one form is refused.
Release 0.4.27 checks five of the rules.

The test's table `DISAGREEMENTS` lists what is left, each with the reason,
and the test fails when the two differ on anything the table does not
list:

- **One rule that `inspect` does not refuse for.** A vCon with no `vcon`
  member breaks `4.1.1-present` in the model, which is of 0.5.0 alone. The
  reader takes it when it keeps the rest of the rules of 0.5.0 or of 0.4.0,
  so that a vCon written before the member was required still reads.
  `violations` reports the rule; `inspect` does not refuse for it.
- **33 rules the reader has and the model does not.** They are on what the
  model does not read, as the next section says: the syntax of a date, a
  uuid, a DID, a media type, a content hash and a URL; inline and external
  content; the members of a party; the types of the members that hold no
  index; the channels of a recording; and `must_support`, the name
  `critical` had before 0.4.0, which the reader still reads on purpose. The
  test checks that the table lists exactly these rules.

CI builds the model, runs the oracle again and fails when its output is not
the committed file byte for byte.

## What the model does not cover

- **The signed and encrypted forms** beyond their markers: nothing of JWS
  or JWE, no header parameter, no algorithm, no signature and no
  decryption (§6.2, §6.3). The oracle gives such a body no verdict.
- **Cryptography and hashes**: a `content_hash` is not computed or
  compared.
- **The syntax of Strings**: a Date, a uuid, a media type, a URL and a
  ContentHash are each any String (§2.2). Numbers are integers; an
  UnsignedFloat such as a `duration` is not modelled.
- **Media and content**: inline and external files (§2.3, §2.4), `body`,
  `encoding`, `mediatype` and what a recording holds. The number of
  channels of a recording is not known to the model, so the range of an
  event's `channel` (§4.3.6) is not checked.
- **Parties and redaction**: the members of a Party Object (§4.4),
  `redacted_strings` and the `__REDACTED_REF_` placeholders (§4.1.16,
  §4.8), and the members of a Redacted_segments Object (§4.5.12).
- **Extensions' own rules**: the model knows an extension by its name in
  `extensions` and `critical` only. An Event Object or a Dialog Object of a
  type the draft does not define is checked for `type` and `time` and the
  rules that hold for every type.
- **Every SHOULD.** The model holds the MUSTs.
- **gzip, JSON text, duplicate member names and depth**: the model starts
  from a parsed value, and a lookup takes the first member of a name.

## Building it

Install [elan](https://github.com/leanprover/elan); `formal/lean/lean-toolchain`
names the Lean version, and CI pins the same version by sha256.

```sh
cd formal/lean
lake build                                # check every proof
lake exe oracle > vectors/core-05.jsonl   # write the vectors again
```

After a change to the rules or to the generator, write the vectors again
and run the comparison:

```sh
scripts/nextest.sh run -p vcon --test lean_oracle
```

The model needs no library beyond Lean's own, and builds in under a minute.
