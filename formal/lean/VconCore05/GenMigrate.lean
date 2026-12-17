/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.Migrate
import VconCore05.Gen

/-!
# The 0.4.0 vCons the oracle migrates

Nothing here is proved; `migrate_valid` is about every 0.4.0 vCon, and these
vectors let a migration written in another language be compared with
`migrate` on a bounded set.

The set is six valid, migratable 0.4.0 vCons and every vCon one edit away
from one of them (`VconCore05.Gen.editsWith`), and two more that are not
edited: together they hold each Dialog Object type of -04, a
`party_history`, the three shapes of a `transfer`, a `recording-set`,
`redacted`, `amended` and `critical`.
-/

namespace VconCore05.GenMigrate

open VconCore05 VconCore05.Gen

def top04 : List (String × Json) :=
  [("vcon", s "0.4.0"), ("uuid", uuid), ("created_at", date)]

/-- `top04` and an `extensions` member: the Rust migration refuses a member
0.4.0 does not define in a vCon that lists no extension, and most edits add
one. -/
def listed04 : List (String × Json) := top04 ++ [("extensions", a [s "x-supported"])]

def basePlain : Json := o (listed04 ++ [
  ("parties", a [o [], o [], o []]),
  ("dialog", a [
    o [("type", s "recording"), ("start", date), ("parties", a [n 0, a [n 1, n 2]]),
       ("originator", n 1)],
    o [("type", s "text"), ("start", date), ("parties", a [n 1, n 0])],
    o [("type", s "incomplete"), ("start", date), ("parties", a [n 2, n 0]), ("originator", n 0),
       ("disposition", s "busy")]]),
  ("attachments", a [o [("start", date), ("party", n 0), ("dialog", n 0)]]),
  ("analysis", a [o [("type", s "summary"), ("vendor", s "v"), ("dialog", a [n 0, n 1])]])])

def baseHistory : Json := o (listed04 ++ [
  ("parties", a [o [], o []]),
  ("dialog", a [
    o [("type", s "recording"), ("start", date), ("parties", a [n 0, n 1]),
       ("party_history", a [
         o [("party", n 1), ("time", date), ("event", s "join")],
         o [("party", n 0), ("time", date), ("event", s "keydown"), ("button", s "5")],
         o [("party", n 1), ("time", date), ("event", s "hold"), ("button", s "5")]])]])])

/-- Three recordings and a `transfer` with the members `extra`. -/
def transfer (extra : List (String × Json)) : Json := o (listed04 ++ [
  ("parties", a [o [], o [], o []]),
  ("dialog", a [
    o [("type", s "recording"), ("parties", a [n 0, n 1])],
    o [("type", s "recording"), ("parties", n 0)],
    o [("type", s "recording"), ("parties", n 2)],
    o ([("type", s "transfer"), ("start", date), ("transferor", n 0), ("transferee", n 1),
        ("original", n 0)] ++ extra)])])

def baseConsultative : Json :=
  transfer [("transfer_target", n 2), ("consultation", n 1), ("target_dialog", n 2)]

def baseBlind : Json := transfer [("transfer_target", n 2), ("target_dialog", n 2)]

def baseAbandoned : Json := transfer []

def baseSet : Json := o (listed04 ++ [
  ("parties", a [o [], o []]),
  ("dialog", a [
    o [("type", s "recording"), ("start", date), ("parties", n 0)],
    o [("type", s "recording"), ("start", date), ("parties", n 1)],
    o [("type", s "recording-set"), ("recordings", a [n 0, n 1])]])])

def baseRedacted : Json := o (top04 ++ [
  ("extensions", a [s "x-other"]),
  ("critical", a [s "x-supported"]),
  ("redacted", o [("uuid", uuid), ("type", s "pii"), ("url", s "https://h/v"),
    ("content_hash", s "sha512-eA")]),
  ("parties", a [])])

def baseAmended : Json := o (top04 ++ [
  ("amended", o [("uuid", uuid)]),
  ("parties", a [o []])])

/-- The vCons that are edited. -/
def bases : List Json :=
  [basePlain, baseHistory, baseConsultative, baseSet, baseRedacted, baseAmended]

/-- The values a member's value is replaced with. -/
def aliens : List Json := [.null, .num (-1), n 7, s "x", a [], a [n 1], o []]

/-- The names added to an object: those 0.4.0 has and 0.5.0 removed or
renamed, those only 0.5.0 defines, and one no draft defines. -/
def names : List String :=
  ["vcon", "extensions", "critical", "must_support", "redacted", "amended", "redacted_from",
   "amended_from", "group", "sessions", "events", "originator", "party_history", "recordings",
   "transferee", "transferor", "transfer_target", "original", "consultation", "target_dialog",
   "redacted_segments", "session", "analysis", "disposition", "button", "x_unknown"]

def vectors : List Json :=
  (bases.flatMap fun b => b :: editsWith aliens names 0 b) ++ [baseBlind, baseAbandoned]

/-- One line of the migration file: a 0.4.0 vCon, whether the model holds it
a valid 0.4.0 vCon (`valid04`) that the migration is defined for
(`migratable`), what `migrate` makes of it, and whether that keeps every
0.5.0 rule of the model (`valid05`). `migrate` is total: `migrated` is given
for every line, and `migrate_valid` speaks of the lines where the first two
are true. -/
def judge (id : Nat) (v : Json) : Json :=
  let m := migrate v
  o [("id", n id), ("valid04", .bool (valid04 supported v)), ("migratable", .bool (migratable v)),
     ("valid05", .bool (validAll supported m)), ("vcon", v), ("migrated", m)]

/-- The first line of the migration file. -/
def header : Json :=
  o [("draft", s "draft-ietf-vcon-vcon-core-05"), ("from", s "0.4.0"),
     ("supported", strs supported), ("vectors", n vectors.length)]

end VconCore05.GenMigrate
