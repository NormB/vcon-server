/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.Rules
import VconCore05.Render

/-!
# The bounded set of vCons the oracle judges

Nothing here is proved; the model's verdict on each vector is computed by
the definitions that the theorems are about.

The set is the union of:

* `markerVectors`: every subset of the four pair names of §6.4 beside no
  unsigned marker, each one alone and all six; every subset of the six
  unsigned markers, on a body that has `vcon`, `uuid` and `created_at`, and
  on a body that has `vcon` only;
* `extensionVectors`: every pairing of five values of `extensions` with five
  of `critical`;
* `eventVectors`: for each Event Object type of §4.3.1 and one type the
  draft does not define, a valid Event Object and that object with each
  parameter of Tables 2 to 4 added or removed in turn;
* `mutationVectors`: six valid vCons, and every vCon one edit away from
  one of them. An edit removes a member, replaces a member's value with one
  of `aliens`, adds a member named in `extraNames` to an object, or drops or
  appends an element of an array.

All vectors are small: at most three parties, sessions and dialogs.
-/

namespace VconCore05.Gen

open VconCore05

def s (x : String) : Json := .str x
def n (x : Nat) : Json := .num (.ofNat x)
def o (kvs : List (String × Json)) : Json := .obj kvs
def a (xs : List Json) : Json := .arr xs

/-- A uuid in the RFC 9562 text form. -/
def uuid : Json := s "018e3f72-c3a8-8b8e-b468-6dbb19d3e9d1"

/-- A Date (§2.2). -/
def date : Json := s "2026-10-23T00:00:00Z"

/-- The extension name the oracle's reader supports. -/
def supported : List String := ["x-supported"]

/-- The members every valid vector starts with. -/
def top : List (String × Json) :=
  [("vcon", s "0.5.0"), ("uuid", uuid), ("created_at", date)]

/-! ## The valid vCons that are edited -/

def baseSessions : Json := o (top ++ [
  ("parties", a [o [], o []]),
  ("sessions", a [
    o [("start", date), ("parties", a [n 0, n 1]), ("originator", n 0), ("dialog", a [n 0, n 1]),
       ("sessions", a [o [("session", n 1), ("type", s "child")]])],
    o [("dialog", a [n 1])]]),
  ("dialog", a [
    o [("type", s "recording"), ("start", date), ("parties", a [n 0, a [n 1], .null])],
    o [("type", s "incomplete"), ("disposition", s "failed"), ("parties", n 0)],
    o []])])

def baseEvents : Json := o (top ++ [
  ("parties", a [o [], o []]),
  ("sessions", a [o [("dialog", a [n 0])]]),
  ("dialog", a [o [("type", s "recording"), ("parties", a [n 0, n 1])]]),
  ("events", a [
    o [("type", s "join"), ("time", date), ("sessions", a [n 0]), ("party", n 0)],
    o [("type", s "keydown"), ("time", date), ("sessions", n 0), ("party", n 1),
       ("button", s "5")],
    o [("type", s "x-custom"), ("time", date), ("dialog", a [n 0])]])])

def baseTransfer : Json := o (top ++ [
  ("parties", a [o [], o [], o []]),
  ("sessions", a [o [("dialog", a [n 0])], o [], o []]),
  ("dialog", a [o [("type", s "recording"), ("parties", a [n 0, n 1])]]),
  ("events", a [
    o [("type", s "consultative-transfer"), ("time", date), ("sessions", n 0), ("party", n 0),
       ("transferee", n 1), ("transfer_target", n 2), ("consultation", n 1),
       ("target_session", n 2)],
    o [("type", s "channel-contributors"), ("time", date), ("dialog", n 0), ("channel", n 0),
       ("contributors", a [n 0, n 1])]])])

def baseAnalysis : Json := o (top ++ [
  ("parties", a [o []]),
  ("sessions", a [o [("dialog", a [n 0])]]),
  ("dialog", a [o [("type", s "text"), ("parties", n 0)]]),
  ("attachments", a [
    o [("party", n 0), ("dialog", n 0)],
    o [("party", n 0), ("session", a [n 0])]]),
  ("analysis", a [
    o [("type", s "summary"), ("vendor", s "v"), ("dialog", n 0)],
    o [("vendor", s "v"), ("dialog", a [n 0]), ("sessions", n 0), ("attachment", a [n 0, n 1]),
       ("analysis", n 0)]])])

def baseRedacted : Json := o (top ++ [
  ("updated_at", date),
  ("subject", s "s"),
  ("extensions", a [s "x-supported", s "x-other"]),
  ("critical", a [s "x-supported"]),
  ("redacted_from", o [("uuid", uuid), ("type", s "pii"), ("url", s "https://h/v"),
    ("content_hash", s "sha512-x")]),
  ("parties", a [])])

def baseAmended : Json := o (top ++ [
  ("amended_from", o [("url", s "https://h/v"), ("content_hash", s "sha512-x")]),
  ("parties", a [o []])])

def bases : List Json :=
  [baseSessions, baseEvents, baseTransfer, baseAnalysis, baseRedacted, baseAmended]

/-! ## Edits -/

/-- The values a member's value is replaced with. -/
def aliens : List Json :=
  [.null, .bool true, .num (-1), n 7, s "x", a [], a [n 7], a [s "x"], o []]

/-- The names added to an object: every name a rule reads, at any level, the
names 0.5.0 removed, `must_support` (the name of `critical` before 0.4.0),
and one no draft defines. -/
def extraNames : List String :=
  ["vcon", "uuid", "extensions", "critical", "created_at", "updated_at", "redacted_from",
   "amended_from", "redacted", "amended", "group", "sessions", "parties", "events", "dialog",
   "analysis", "attachments", "must_support", "payload", "ciphertext",
   "type", "time", "originator", "session", "button", "channel", "contributors",
   "transferee", "transferor", "transfer_target", "original", "consultation",
   "target_dialog", "target_session", "party", "party_history", "recordings",
   "recording_set", "mediatype", "filename", "body", "encoding", "url", "content_hash",
   "message_id", "redacted_segments", "disposition", "vendor", "attachment", "x_unknown"]

def setAt {α : Type} (xs : List α) (i : Nat) (x : α) : List α := xs.set i x

/-- Every value one edit away from `j`. `depth` counts the objects above
`j`; members are added to the top-level object and to the Objects of its
arrays only. -/
partial def edits (depth : Nat) (j : Json) : List Json :=
  match j with
  | .obj kvs =>
    let idx := List.range kvs.length
    let removed := idx.map fun i => Json.obj (kvs.eraseIdx i)
    let replaced := idx.flatMap fun i =>
      match kvs[i]? with
      | some (k, _) => aliens.map fun x => Json.obj (setAt kvs i (k, x))
      | none => []
    let inner := idx.flatMap fun i =>
      match kvs[i]? with
      | some (k, v) => (edits (depth + 1) v).map fun v' => Json.obj (setAt kvs i (k, v'))
      | none => []
    let added :=
      if depth ≤ 1 then
        (extraNames.filter fun k => (lookup k kvs).isNone).map fun k =>
          Json.obj (kvs ++ [(k, n 0)])
      else []
    removed ++ replaced ++ inner ++ added
  | .arr xs =>
    let idx := List.range xs.length
    let inner := idx.flatMap fun i =>
      match xs[i]? with
      | some x => (edits depth x).map fun x' => Json.arr (setAt xs i x')
      | none => []
    let shorter := if xs.isEmpty then [] else [Json.arr xs.dropLast]
    inner ++ shorter ++ [Json.arr (xs ++ [n 7]), Json.arr (xs ++ [o []])]
  | _ => []

def mutationVectors : List Json := bases.flatMap fun b => b :: edits 0 b

/-! ## The forms -/

/-- Every sublist of a list. -/
def sublists {α : Type} : List α → List (List α)
  | [] => [[]]
  | x :: r => let rest := sublists r; rest ++ rest.map (x :: ·)

def pairNames : List String := ["payload", "signatures", "ciphertext", "recipients"]

def markerMembers (names : List String) : List (String × Json) :=
  names.map fun k => (k, if pairNames.contains k then s "x" else a [])

/-- The choices of unsigned markers set beside each choice of pair names:
none, each one alone, and all six. -/
def markerChoices : List (List String) :=
  [] :: unsignedMarkers.map ([·]) ++ [unsignedMarkers]

def markerVectors : List Json :=
  ((sublists pairNames).flatMap fun ps =>
    markerChoices.map fun us => o (top ++ markerMembers (us ++ ps))) ++
  ((sublists unsignedMarkers).map fun us => o (top ++ markerMembers us)) ++
  ((sublists unsignedMarkers).map fun us => o (("vcon", s "0.5.0") :: markerMembers us))

/-! ## `extensions` and `critical` -/

def nameChoices : List (Option (List String)) :=
  [none, some [], some ["x-supported"], some ["x-other"], some ["x-supported", "x-other"]]

/-- Every pairing of five values of `extensions` with five of `critical`,
where the reader supports `x-supported` and not `x-other` (§2.5, §4.1.3,
§4.1.4). -/
def extensionVectors : List Json :=
  nameChoices.flatMap fun e => nameChoices.map fun c =>
    o (top ++ [("parties", a [])] ++
      (match e with | some xs => [("extensions", a (xs.map s))] | none => []) ++
      (match c with | some xs => [("critical", a (xs.map s))] | none => []))

/-! ## The Event Object tables -/

/-- The parameters of Tables 2 to 4 other than `type` and `time`, each with
a value that is valid where the parameter is allowed. -/
def eventParams : List (String × Json) :=
  [("sessions", n 0), ("party", n 0), ("dialog", n 0), ("channel", n 0),
   ("contributors", n 1), ("button", s "5"), ("transferee", n 1), ("transfer_target", n 2),
   ("consultation", n 1), ("target_session", n 2)]

/-- A valid Event Object of each type: the type, and the parameters it
carries. -/
def eventTypes : List (String × List String) :=
  (partyEventTypes.map fun t => (t, ["sessions", "party"])) ++
  (keyEventTypes.map fun t => (t, ["sessions", "party", "button"])) ++
  [("consultation-start", ["sessions", "party", "transferee", "transfer_target", "consultation"]),
   ("blind-transfer", ["sessions", "party", "transferee", "transfer_target", "target_session"]),
   ("consultative-transfer",
     ["sessions", "party", "transferee", "transfer_target", "consultation", "target_session"]),
   ("transfer-abandoned", ["sessions", "party", "transferee"]),
   ("channel-contributors", ["dialog", "channel"]),
   ("x-custom", [])]

def eventWith (t : String) (ps : List String) : Json :=
  o ([("type", s t), ("time", date)] ++ eventParams.filter fun p => ps.contains p.1)

def withEvent (e : Json) : Json := o (top ++ [
  ("parties", a [o [], o [], o []]),
  ("sessions", a [o [("dialog", a [n 0])], o [], o []]),
  ("dialog", a [o [("type", s "recording"), ("parties", a [n 0, n 1])],
    o [("type", s "text"), ("parties", n 0)]]),
  ("events", a [e])])

def toggle (ps : List String) (p : String) : List String :=
  if ps.contains p then ps.filter (· != p) else ps ++ [p]

def eventVectors : List Json :=
  eventTypes.flatMap fun (t, ps) =>
    withEvent (eventWith t ps) ::
      (eventParams.map fun p => withEvent (eventWith t (toggle ps p.1))) ++
      -- §4.3.3: an array of one index where a transfer type needs a single index,
      -- and §4.3.5: a `channel-contributors` event on a Dialog Object that is no recording.
      [withEvent (o ([("type", s t), ("time", date)] ++
          (eventParams.filter fun p => ps.contains p.1).map fun p =>
            if p.1 = "sessions" then (p.1, a [n 0]) else if p.1 = "dialog" then (p.1, n 1) else p))]

/-- Every vector, in the order written. -/
def vectors : List Json :=
  markerVectors ++ extensionVectors ++ eventVectors ++ mutationVectors

/-! ## The verdict -/

def strs (xs : List String) : Json := a (xs.map s)

/-- One line of the vector file: the model's reading of `v`.

* `form`: `unsigned`, `signed`, `encrypted`, `none` or `ambiguous` (§6.4).
* `verdict`: `valid` or `invalid` for a body in the unsigned form or in no
  one form; `not-modelled` for a signed or encrypted body, whose content the
  model does not read.
* `rules`: the id of every rule the body breaks, in the order of the draft;
  `rule` is the first. -/
def judge (id : Nat) (v : Json) : Json :=
  let (form, verdict, broken) : String × String × List String :=
    match classify v with
    | .none => ("none", "invalid", ["6.4-no-form"])
    | .ambiguous => ("ambiguous", "invalid", ["6.4-one-form"])
    | .one .signed => ("signed", "not-modelled", [])
    | .one .encrypted => ("encrypted", "not-modelled", [])
    | .one .unsigned =>
      let broken := violations supported v
      ("unsigned", if valid05 supported v then "valid" else "invalid", broken)
  o [("id", n id), ("form", s form), ("verdict", s verdict),
     ("rule", match broken.head? with | some r => s r | none => .null),
     ("rules", strs broken), ("vcon", v)]

/-- The first line of the vector file. -/
def header : Json :=
  o [("draft", s "draft-ietf-vcon-vcon-core-05"), ("supported", strs supported),
     ("vectors", n vectors.length), ("rules", strs (rules.map (·.id)))]

end VconCore05.Gen
