/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.Core04

/-!
# Migration of a 0.4.0 unsigned vCon to 0.5.0 (-05 Appendix A.1)

`migrate` does what the items of Appendix A.1 say, one step for each item
that concerns the unsigned form. Where A.1 leaves a choice open, the choice
taken is stated at the definition.

What A.1 leaves open, and the reading taken here:

* Item 2 adds "a Session Object which references all of its Dialog Objects";
  items 3, 4 and 6 speak of "the Session Object for the Dialog Object" and
  "for that message". Both are written: Session 0 references every Dialog
  Object, and Session `i + 1` is the Session Object of Dialog Object `i`.
* Item 5 moves `originator` to "the Session Object": to Session `i + 1`.
* Item 4 does not say which transfer Event Object types a `transfer` Dialog
  Object becomes. With `transfer_target`, `target_dialog` and `consultation`
  it becomes `consultation-start` and `consultative-transfer`; with the first
  two only, `blind-transfer`; otherwise `transfer-abandoned`. The one time
  -04 holds for it, its `start`, is the `time` of each.
* A.1 does not say what the receivers of a `recording` are. The Session
  Object of a Dialog Object gets all of that Dialog Object's parties.
-/

namespace VconCore05

def natJ (n : Nat) : Json := .num (.ofNat n)

def natsJ (ns : List Nat) : Json := .arr (ns.map natJ)

/-- The single index under `k`, if `k` is an UnsignedInt. -/
def one? (o : Json) (k : String) : Option Nat := (refs .one o k).head?

/-- A member list of no or one member. -/
def opt (k : String) (v : Option Json) : List (String × Json) :=
  match v with
  | some x => [(k, x)]
  | none => []

/-- The index of the Session Object written for Dialog Object `i`. -/
def sessionOf (i : Nat) : Nat := i + 1

/-! ## Dialog Objects -/

/-- A.1: "Each removed "transfer" and "recording-set" type Dialog Object is
replaced by an empty Dialog Object". -/
def gone (d : Json) : Bool := d.strIs "type" "transfer" || d.strIs "type" "recording-set"

/-- A.1: the `parties` of a `text` and of an `incomplete` Dialog Object are
reduced. -/
def narrowed (d : Json) : Bool := d.strIs "type" "text" || d.strIs "type" "incomplete"

/-- A.1: the Dialog Object parameters 0.5.0 removed. -/
def removedDialog : List String :=
  ["originator", "party_history", "recordings", "recording_set",
   "transferee", "transferor", "transfer_target", "original", "consultation",
   "target_dialog"]

/-- A.1: the sender of a 0.4.0 `text` Dialog Object is "the first party ...
unless originator was set"; the originator of an `incomplete` one is "the
originator, or the first party if originator is not set". -/
def sender (d : Json) : Option Nat :=
  match one? d "originator" with
  | some o => some o
  | none => (refs .channels d "parties").head?

def migrateDialog (d : Json) : Json :=
  if gone d then .obj []
  else if narrowed d then
    match sender d with
    | some p => (d.eraseAll removedDialog).set "parties" (natJ p)
    | none => d.eraseAll removedDialog
  else d.eraseAll removedDialog

/-! ## Session Objects -/

/-- The Dialog Objects of the Session Object of Dialog Object `i`: the
`recordings` of a `recording-set` (A.1 item 9), none for a `transfer`, which
held no conversation, and `i` itself otherwise. -/
def sessionDialogs (i : Nat) (d : Json) : List Nat :=
  if d.strIs "type" "recording-set" then refs .many d "recordings"
  else if d.strIs "type" "transfer" then []
  else [i]

/-- The Session Object of Dialog Object `i`: its Dialog Objects, all of the
parties of the 0.4.0 Dialog Object (A.1 item 6), and its `originator` (A.1
item 5). -/
def sessionFor (i : Nat) (d : Json) : Json :=
  .obj (("dialog", natsJ (sessionDialogs i d)) ::
        ("parties", natsJ (refs .channels d "parties")) ::
        opt "originator" ((one? d "originator").map natJ))

/-- A.1 item 2: "A 0.4.0 vCon is migrated by adding a Session Object which
references all of its Dialog Objects." -/
def sessionAll (n : Nat) : Json := .obj [("dialog", natsJ (List.range n))]

/-! ## Event Objects -/

def isKeyEvent (ph : Json) : Bool :=
  match ph.get? "event" with
  | some (.str t) => keyEventTypes.contains t
  | _ => false

/-- A.1 item 3: "Each Party_History Object becomes an Event Object, with
"event" renamed to "type", whose sessions parameter references the Session
Object for the Dialog Object from which it came. The converted Event Object
does not reference the Dialog Object". `button` is kept for the key event
types only, as §4.3.8 forbids it elsewhere. -/
def historyEvent (i : Nat) (ph : Json) : Json :=
  .obj (opt "type" (ph.get? "event") ++ opt "time" (ph.get? "time") ++
        [("sessions", natJ (sessionOf i))] ++ opt "party" (ph.get? "party") ++
        (if isKeyEvent ph then opt "button" (ph.get? "button") else []))

/-- The members every transfer Event Object of one `transfer` Dialog Object
shares: A.1 item 4, ""transferor" becomes "party", and the Dialog Objects
referenced by "original", "consultation" and "target_dialog" are each
referenced through a Session Object". -/
def transferBase (d : Json) : List (String × Json) :=
  opt "time" (d.get? "start") ++
  opt "sessions" ((one? d "original").map fun o => natJ (sessionOf o)) ++
  opt "party" (d.get? "transferor") ++
  opt "transferee" (d.get? "transferee")

/-- One transfer Event Object: its type, the shared members, and those of
`transfer_target` (a party), `consultation` and `target_session` (sessions)
that its type takes. -/
def transferEvent (d : Json) (type : String) (target consultation targetSession : Option Nat) :
    Json :=
  .obj (("type", .str type) :: (transferBase d ++
    opt "transfer_target" (target.map natJ) ++
    opt "consultation" (consultation.map natJ) ++
    opt "target_session" (targetSession.map natJ)))

/-- A.1 item 4: "Each "transfer" type Dialog Object becomes one or two Event
Objects". -/
def transferEvents (d : Json) : List Json :=
  match one? d "transfer_target", one? d "target_dialog", one? d "consultation" with
  | some t, some g, some c =>
    [transferEvent d "consultation-start" (some t) (some (sessionOf c)) none,
     transferEvent d "consultative-transfer" (some t) (some (sessionOf c)) (some (sessionOf g))]
  | some t, some g, none =>
    [transferEvent d "blind-transfer" (some t) none (some (sessionOf g))]
  | t, _, c =>
    [transferEvent d "transfer-abandoned" t (c.map sessionOf) none]

/-- The Event Objects that Dialog Object `i` becomes. -/
def dialogEvents (i : Nat) (d : Json) : List Json :=
  (d.items "party_history").map (historyEvent i) ++
    (if d.strIs "type" "transfer" then transferEvents d else [])

/-! ## The top-level object -/

/-- A.1 items 7 and 8: a parameter is renamed. -/
def rename (v : Json) (old new : String) : Json :=
  match v.get? old with
  | some x => (v.erase old).set new x
  | none => v

/-- A.1 item 12 with §4.1.3: "Each extension name listed in the critical
parameter MUST also be listed in the extensions parameter". A 0.4.0 vCon
"which uses an extension that is not listed in its extensions parameter is
migrated by adding the extension name"; the names the vCon itself gives are
those of `critical`. -/
def listCritical (v : Json) : Json :=
  if (v.names "critical").isEmpty then v
  else
    v.set "extensions" (.arr (((v.names "extensions") ++
      (v.names "critical").filter fun c => !(v.names "extensions").contains c).map .str))

/-- The migration of Appendix A.1. -/
def migrate (v : Json) : Json :=
  let ds := dialogs v
  ((((listCritical ((rename (rename (v.set "vcon" (.str "0.5.0"))
      "redacted" "redacted_from") "amended" "amended_from"))).set
    "dialog" (.arr (ds.map migrateDialog))).set
    "sessions" (.arr (sessionAll ds.length :: ds.mapIdx sessionFor))).set
    "events" (.arr (ds.mapIdx dialogEvents).flatten))

/-- The 0.4.0 vCons the migration is defined for.

* No top-level member is named `redacted_from`, `amended_from` or `group`,
  no Dialog Object has `redacted_segments`, no Attachment Object has
  `session`, and no Analysis Object has `sessions` or `analysis`: 0.4.0 does
  not define these names, and a 0.4.0 vCon that uses one as an unknown member
  means something else by it than 0.5.0 does.
* Every `transfer` Dialog Object has `start`, `transferor`, `transferee` and
  `original`. -04 makes `start` optional and the three others a SHOULD for
  it, and -05 makes `time`, `party`, `transferee` and `sessions` mandatory in
  every transfer Event Object, so a `transfer` Dialog Object without one of
  them has no valid image (see `migrate_needs_transfer_start`). -/
def migratable (v : Json) : Bool :=
  !v.has "redacted_from" && !v.has "amended_from" && !v.has "group" &&
  ((dialogs v).all fun d => !d.has "redacted_segments") &&
  ((attachments v).all fun a => !a.has "session") &&
  ((analyses v).all fun a => !a.has "sessions" && !a.has "analysis") &&
  ((dialogs v).all fun d => !d.strIs "type" "transfer" ||
    (d.hasStr "start" && d.has "transferor" && d.has "transferee" && d.has "original"))

end VconCore05
