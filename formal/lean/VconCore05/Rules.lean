/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.Form

/-!
# The structural rules of an unsigned 0.5.0 vCon

Each rule is a decidable predicate on a JSON value, named by the section of
draft-ietf-vcon-vcon-core-05 that states it. `rules` lists them in the order
of the draft, `valid05` is their conjunction for a body in the unsigned form,
and `violations` names the rules a body breaks.

A rule id is the section number and a word. Where vcon-server's gap analysis
of -05 has a row for the statement, the id is that row's.

Where the draft is unclear the stricter reading is taken; each is marked
**Stricter reading** where it is taken.

Not in this module, and stated in `More`: the syntax of a String (Date,
uuid, media type, URL, ContentHash), inline and external content (§2.3,
§2.4), the Party Object's members (§4.4), `redacted_strings` (§4.1.16,
§4.8), `redacted_segments`' own members (§4.5.12) and the channel count of
a recording (§4.3.6). Not modelled at all: a fraction (UnsignedFloat), every
SHOULD, and the signed and encrypted forms beyond their markers (§6.2,
§6.3).
-/

namespace VconCore05

/-! ## The arrays of a vCon -/

def parties (v : Json) : List Json := v.items "parties"
def dialogs (v : Json) : List Json := v.items "dialog"
def sessions (v : Json) : List Json := v.items "sessions"
def events (v : Json) : List Json := v.items "events"
def attachments (v : Json) : List Json := v.items "attachments"
def analyses (v : Json) : List Json := v.items "analysis"

/-! ## §4.1 The top-level object -/

/-- §4.1.1 with §2.2 "All parameters are assumed to be mandatory unless
otherwise noted": `vcon: "String"` carries no "(optional)".
**Stricter reading**: the parameter is deprecated and the informative schema of Appendix C
does not require it; the stricter reading requires it. -/
def vconPresent (v : Json) : Bool := v.has "vcon"

/-- §4.1.1: "For syntax defined in this document, the string MUST have the
value: "0.5.0"". -/
def vconValue (v : Json) : Bool := !v.has "vcon" || v.strIs "vcon" "0.5.0"

/-- §4.1.2: "All vCon documents MUST have the uuid parameter and value
set." -/
def uuidPresent (v : Json) : Bool := v.has "uuid"

/-- §4.1.2: `uuid: "String"`. -/
def uuidType (v : Json) : Bool := v.strOrAbsent "uuid"

/-- §4.1.3: `extensions: "String[]"`. -/
def extensionsType (v : Json) : Bool := v.strArrOrAbsent "extensions"

/-- §4.1.4: `critical: "String[]"`. -/
def criticalType (v : Json) : Bool := v.strArrOrAbsent "critical"

/-- §4.1.3: "Each extension name listed in the critical parameter MUST also
be listed in the extensions parameter". -/
def criticalSubset (v : Json) : Bool :=
  (v.names "critical").all fun c => (v.names "extensions").contains c

/-- §2.5, §4.1.4: "An implementation that does not recognize or support the
extensions listed in the critical parameter MUST NOT attempt to process or
operate on the vCon, except to reject it or report unsupported content."
`supported` is the set of extension names the reader supports. -/
def criticalSupported (supported : List String) (v : Json) : Bool :=
  (v.names "critical").all fun c => supported.contains c

/-- §4.1.5: "The created_at parameter ... MUST be present". -/
def createdAtPresent (v : Json) : Bool := v.has "created_at"

/-- §4.1.5: `created_at: "Date"`; a Date is a String (§2.2). -/
def createdAtType (v : Json) : Bool := v.strOrAbsent "created_at"

/-- §4.1.6: `updated_at: "Date"`. -/
def updatedAtType (v : Json) : Bool := v.strOrAbsent "updated_at"

/-- §4.1.8, §4.1.9: `redacted_from` and `amended_from` are each "mutually
exclusive with" the other. -/
def linkExclusive (v : Json) : Bool := !(v.has "redacted_from" && v.has "amended_from")

/-- §4.1.8 (Redacted_from Object): a Redacted_from Object has `type: "String"`.
**Stricter reading**: no "(optional)" mark, so it is required. -/
def redactedFromType (v : Json) : Bool :=
  match v.get? "redacted_from" with
  | none => true
  | some r => r.isObj && r.hasStr "type"

/-- §4.1.8 (Redacted_from Object): "content_hash MUST be included if url is provided." -/
def redactedFromHash (v : Json) : Bool :=
  match v.get? "redacted_from" with
  | none => true
  | some r => !r.has "url" || r.has "content_hash"

/-- §4.1.9 (Amended_from Object): `uuid: "String" (optional if external reference provided)`.
**Stricter reading**: read as "required unless `url` is present". -/
def amendedFromUuid (v : Json) : Bool :=
  match v.get? "amended_from" with
  | none => true
  | some a => a.isObj && (a.has "uuid" || a.has "url")

/-- §4.1.9 (Amended_from Object): "content_hash MUST be provided if url is provided." -/
def amendedFromHash (v : Json) : Bool :=
  match v.get? "amended_from" with
  | none => true
  | some a => !a.has "url" || a.has "content_hash"

/-- Appendix A.1: "The "redacted" parameter was renamed to "redacted_from"".
**Stricter reading**: a name 0.5.0 removed is not an unknown member to ignore; it marks
0.4.0 syntax, so a 0.5.0 vCon that carries it is
refused. -/
def noRedacted (v : Json) : Bool := !v.has "redacted"

/-- Appendix A.1: "The "amended" parameter was renamed to "amended_from"".
**Stricter reading**: as `noRedacted`. -/
def noAmended (v : Json) : Bool := !v.has "amended"

/-- §7.3.2 lists `group` as "reserved for future extension". -05 states no
exclusion rule for it, so the only thing the draft says of `group` is that
the name is reserved.
**Stricter reading**: a reserved name has no defined use in 0.5.0, so it is refused. -/
def groupReserved (v : Json) : Bool := !v.has "group"

/-- §4.1.10 to §4.1.15: each of `sessions`, `parties`, `events`, `dialog`,
`analysis` and `attachments` is an array of Objects. -/
def arrayType (name : String) (v : Json) : Bool := v.objArrOrAbsent name

/-- §4.1.10: "At least one Session Object MUST exist if the Events array or
the Dialog array contain objects."
**Stricter reading**: an empty Dialog Object (`{}`, §4.5.1) is an object and counts.
**Stricter reading**: attachments alone do not require a Session; the draft's "TODO"
is not text. -/
def sessionMust (v : Json) : Bool :=
  ((dialogs v).isEmpty && (events v).isEmpty) || !(sessions v).isEmpty

/-! ## §4.2 Session Object -/

/-- §4.2.3: `parties: "UnsignedInt[]"`, "indices into the parties Object
array". -/
def sessionParties (v : Json) : Bool :=
  (sessions v).all fun s => refOk .many (parties v).length s "parties"

/-- §4.2.4: `originator: "UnsignedInt"`, "the index into the parties Objects
Array". -/
def sessionOriginator (v : Json) : Bool :=
  (sessions v).all fun s => refOk .one (parties v).length s "originator"

/-- §4.2.7: `dialog: "UnsignedInt[]"`, "indices to the dialog in the Dialog
Object array". -/
def sessionDialog (v : Json) : Bool :=
  (sessions v).all fun s => refOk .many (dialogs v).length s "dialog"

/-- §4.2.6: `sessions: "Session_Reference[]"`. -/
def sessionRefsType (v : Json) : Bool :=
  (sessions v).all fun s => s.objArrOrAbsent "sessions"

/-- §4.2.8 (Session_Reference `session`): "The session parameter MUST be provided", and it is "an index
into the sessions Object Array". -/
def sessionRefSession (v : Json) : Bool :=
  (sessions v).all fun s => (s.items "sessions").all fun r =>
    r.has "session" && refOk .one (sessions v).length r "session"

/-- §4.2.8 (Session_Reference `type`): `type: "String"`. The set of values is open to extensions, so
only the type is checked.
**Stricter reading**: no "(optional)" mark, so it is required. -/
def sessionRefType (v : Json) : Bool :=
  (sessions v).all fun s => (s.items "sessions").all fun r => r.hasStr "type"

/-! ## §4.3 Event Object -/

/-- The Event Object types of §4.3.1, grouped as Tables 2 to 4 group them.
`other` is a type this document does not define (§2.5: its Object is
ignored), or an Event Object whose `type` is missing or not a String. -/
inductive Kind where
  | party
  | key
  | consultationStart
  | blindTransfer
  | consultativeTransfer
  | transferAbandoned
  | channelContributors
  | other
  deriving DecidableEq, Repr

/-- §4.3.1 (Party Event Types): the party event types. -/
def partyEventTypes : List String := ["join", "drop", "hold", "unhold", "mute", "unmute"]

/-- §4.3.1 (Key Event Types): the key event types. -/
def keyEventTypes : List String := ["keydown", "keyup"]

def kindOfType (t : String) : Kind :=
  if partyEventTypes.contains t then .party
  else if keyEventTypes.contains t then .key
  else if t = "consultation-start" then .consultationStart
  else if t = "blind-transfer" then .blindTransfer
  else if t = "consultative-transfer" then .consultativeTransfer
  else if t = "transfer-abandoned" then .transferAbandoned
  else if t = "channel-contributors" then .channelContributors
  else .other

def kindOf (e : Json) : Kind :=
  match e.get? "type" with
  | some (.str t) => kindOfType t
  | _ => .other

/-- Whether an Event Object's type is one this document defines. -/
def isCore (e : Json) : Bool := kindOf e != .other

/-- §4.3.1 (Transfer Event Types): the transfer event types. -/
def Kind.isTransfer : Kind → Bool
  | .consultationStart | .blindTransfer | .consultativeTransfer | .transferAbandoned => true
  | _ => false

/-- A cell of Tables 2 to 4. SN (SHOULD NOT) is read as `O`: the model holds
the MUSTs only. -/
inductive Cell where
  | M
  | O
  | X

def Cell.ok : Cell → Bool → Bool
  | .M, present => present
  | .O, _ => true
  | .X, present => !present

/-- Rows `sessions` and `party` of Tables 2 to 4. -/
def cellPresence : Kind → Cell
  | .channelContributors => .X
  | .other => .O
  | _ => .M

/-- Row `dialog`. -/
def cellDialog : Kind → Cell
  | .channelContributors => .M
  | _ => .O

/-- Row `channel`. -/
def cellChannel : Kind → Cell
  | .channelContributors => .M
  | .other => .O
  | _ => .X

/-- Row `contributors`. -/
def cellContributors : Kind → Cell
  | .channelContributors | .other => .O
  | _ => .X

/-- Row `button`. -/
def cellButton : Kind → Cell
  | .key => .M
  | _ => .X

/-- Row `transferee`. -/
def cellTransferee (k : Kind) : Cell := if k.isTransfer then .M else .X

/-- Row `transfer_target`. -/
def cellTarget : Kind → Cell
  | .consultationStart | .blindTransfer | .consultativeTransfer => .M
  | .transferAbandoned => .O
  | _ => .X

/-- Row `consultation`. -/
def cellConsultation : Kind → Cell
  | .consultationStart | .consultativeTransfer => .M
  | .transferAbandoned => .O
  | _ => .X

/-- Row `target_session`. -/
def cellTargetSession : Kind → Cell
  | .blindTransfer | .consultativeTransfer => .M
  | .other => .O
  | _ => .X

/-- Tables 2, 3 and 4 of §4.3.1 (Parameter Applicability by Type), with the text of §4.3.3 to §4.3.12 for the
types the tables do not list.

**Stricter reading**: §4.3.8 ("MUST NOT be present in other Event Object types"), §4.3.9
(the same words), §4.3.10 and §4.3.11 ("MUST NOT be present in ... Event
Object types other than the transfer event types") do not say "defined in
this document", unlike §4.3.3 to §4.3.7. They are read as written: `button`,
`transferee`, `transfer_target` and `consultation` are refused in an Event
Object of any other type, extension types included.
**Stricter reading**: `target_session` follows Table 3, as the text of §4.3.12 is cut
short. -/
def cell (k : Kind) (param : String) : Cell :=
  if param = "sessions" ∨ param = "party" then cellPresence k
  else if param = "dialog" then cellDialog k
  else if param = "channel" then cellChannel k
  else if param = "contributors" then cellContributors k
  else if param = "button" then cellButton k
  else if param = "transferee" then cellTransferee k
  else if param = "transfer_target" then cellTarget k
  else if param = "consultation" then cellConsultation k
  else if param = "target_session" then cellTargetSession k
  else .O

/-- §4.3.1: `type: "String"`, mandatory (Tables 2 to 4, row `type`). -/
def eventType (v : Json) : Bool := (events v).all fun e => e.hasStr "type"

/-- §4.3.2: "The time parameter MUST be provided"; a Date is a String. -/
def eventTime (v : Json) : Bool := (events v).all fun e => e.hasStr "time"

/-- The M and X cells of one row of Tables 2 to 4. -/
def eventCells (param : String) (v : Json) : Bool :=
  (events v).all fun e => (cell (kindOf e) param).ok (e.has param)

/-- §4.3.3: "For the transfer event types, the value of the sessions
parameter MUST be a single index". -/
def eventSessionsSingle (v : Json) : Bool :=
  (events v).all fun e => !(kindOf e).isTransfer ||
    match e.get? "sessions" with
    | none => true
    | some j => (idx? .one j).isSome

/-- An index member of an Event Object of a type this document defines.
An Event Object of another type is not read (§2.5, and §4.3.5 lets an
extension type give `dialog` another shape). -/
def eventRef (sh : Shape) (param : String) (n : Json → Nat) (v : Json) : Bool :=
  (events v).all fun e => !isCore e || refOk sh (n v) e param

/-- §4.3.5: "The Dialog Object referenced by a "channel-contributors" type
Event Object MUST be of type "recording"." -/
def eventRecording (v : Json) : Bool :=
  (events v).all fun e => kindOf e != .channelContributors ||
    (refs .one e "dialog").all fun i =>
      match (dialogs v)[i]? with
      | some d => d.strIs "type" "recording"
      | none => true

/-! ## §4.5 Dialog Object -/

/-- §4.5.1: "The type parameter MUST be present in all Dialog Objects,
unless the Dialog Object is completely empty." -/
def dialogTypePresent (v : Json) : Bool :=
  (dialogs v).all fun d => d.members.isEmpty || d.has "type"

/-- §4.5.1: `type: "String"`. The set of values is open to extensions. -/
def dialogTypeString (v : Json) : Bool := (dialogs v).all fun d => d.strOrAbsent "type"

/-- Appendix A.1: the Dialog Object parameters 0.5.0 removed with the
`transfer` type. -/
def removedTransferMembers : List String :=
  ["transferee", "transferor", "transfer_target", "original", "consultation", "target_dialog"]

/-- Appendix A.1: "The "transfer" type Dialog Object was replaced by the
transfer Event Object types."
**Stricter reading**: a removed type or member marks 0.4.0 syntax and is refused, not
ignored as an unknown value would be (§2.5). -/
def noTransferDialog (v : Json) : Bool :=
  (dialogs v).all fun d =>
    !d.strIs "type" "transfer" && removedTransferMembers.all fun m => !d.has m

/-- Appendix A.1: "The "recording-set" type Dialog Object, and the
"recordings" and "recording_set" Dialog Object parameters, were replaced by
the Session Object." **Stricter reading**: as `noTransferDialog`. -/
def noRecordingSet (v : Json) : Bool :=
  (dialogs v).all fun d =>
    !d.strIs "type" "recording-set" && !d.has "recordings" && !d.has "recording_set"

/-- Appendix A.1: "The "party_history" Dialog Object parameter was replaced
by the Event Object and the "events" array." **Stricter reading**: as `noTransferDialog`. -/
def noPartyHistory (v : Json) : Bool := (dialogs v).all fun d => !d.has "party_history"

/-- Appendix A.1: "The "originator" Dialog Object parameter was moved to the
Session Object." **Stricter reading**: as `noTransferDialog`. -/
def noDialogOriginator (v : Json) : Bool := (dialogs v).all fun d => !d.has "originator"

/-- §4.5.4: `parties: "UnsignedInt" | "UnsignedInt[]" | ("UnsignedInt" |
"UnsignedInt[]" | null)[]`, indices into the parties array. -/
def dialogParties (v : Json) : Bool :=
  (dialogs v).all fun d => refOk .channels (parties v).length d "parties"

/-- Table 5 (§4.5.1 (Table 5)), the X cells of the `incomplete` column; §4.5.5,
§4.5.6, §4.5.7 and §4.5.11 state each. -/
def incompleteForbidden : List String :=
  ["mediatype", "filename", "body", "encoding", "url", "content_hash", "message_id",
   "redacted_segments"]

def dialogIncompleteX (v : Json) : Bool :=
  (dialogs v).all fun d =>
    !d.strIs "type" "incomplete" || incompleteForbidden.all fun m => !d.has m

/-- §4.5.8: "If the dialog type is "incomplete", it MUST have a disposition
parameter." -/
def dialogDisposition (v : Json) : Bool :=
  (dialogs v).all fun d => !d.strIs "type" "incomplete" || d.has "disposition"

/-! ## §4.6 Attachment Object -/

/-- §4.6.3: "the party index MUST be specified". -/
def attachmentParty (v : Json) : Bool := (attachments v).all fun a => a.has "party"

/-- §4.6.3: `party: "UnsignedInt"`, "the index into the Party Object
array". -/
def attachmentPartyRange (v : Json) : Bool :=
  (attachments v).all fun a => refOk .one (parties v).length a "party"

/-- §4.6.4: "At least one of the dialog or session parameters MUST be
present". -/
def attachmentEither (v : Json) : Bool :=
  (attachments v).all fun a => a.has "dialog" || a.has "session"

/-- §4.6.4: `dialog: "UnsignedInt"`, "the index into the dialog Object
array". -/
def attachmentDialog (v : Json) : Bool :=
  (attachments v).all fun a => refOk .one (dialogs v).length a "dialog"

/-- §4.6.5: `session: "UnsignedInt" | "UnsignedInt[]"`, indices "to the
Session Object array". -/
def attachmentSession (v : Json) : Bool :=
  (attachments v).all fun a => refOk .either (sessions v).length a "session"

/-! ## §4.7 Analysis Object -/

/-- §4.7.2: `dialog: "UnsignedInt" | "UnsignedInt[]"`. -/
def analysisDialog (v : Json) : Bool :=
  (analyses v).all fun a => refOk .either (dialogs v).length a "dialog"

/-- §4.7.3: `sessions: "UnsignedInt" | "UnsignedInt[]"`. -/
def analysisSessions (v : Json) : Bool :=
  (analyses v).all fun a => refOk .either (sessions v).length a "sessions"

/-- §4.7.4: `attachment: "UnsignedInt" | "UnsignedInt[]"`. -/
def analysisAttachment (v : Json) : Bool :=
  (analyses v).all fun a => refOk .either (attachments v).length a "attachment"

/-- §4.7.5: `analysis: "UnsignedInt" | "UnsignedInt[]"`. -/
def analysisAnalysis (v : Json) : Bool :=
  (analyses v).all fun a => refOk .either (analyses v).length a "analysis"

/-- Whether no Analysis Object of `as`, counted from position `i`, lists its
own position in `analysis`. -/
def noSelfFrom (i : Nat) : List Json → Bool
  | [] => true
  | a :: r => !(refs .either a "analysis").contains i && noSelfFrom (i + 1) r

/-- §4.7.5: "An Analysis Object MUST NOT reference itself in the analysis
parameter." -/
def analysisNoSelf (v : Json) : Bool := noSelfFrom 0 (analyses v)

/-- §4.7.8: `vendor: "String"`, with no "(optional)" mark. -/
def analysisVendor (v : Json) : Bool := (analyses v).all fun a => a.hasStr "vendor"

/-! ## The rule list -/

/-- A rule: its id, and its check given the supported extension names. -/
structure Rule where
  id : String
  check : List String → Json → Bool

/-- Every modelled rule of an unsigned 0.5.0 vCon, in the order of the
draft. The form (§6.4) is checked before these, by `classify`. -/
def rules : List Rule := [
  ⟨"4.1.1-present", fun _ => vconPresent⟩,
  ⟨"4.1.1-value", fun _ => vconValue⟩,
  ⟨"4.1.2-present", fun _ => uuidPresent⟩,
  ⟨"4.1.2-type", fun _ => uuidType⟩,
  ⟨"4.1.3-type", fun _ => extensionsType⟩,
  ⟨"4.1.4-type", fun _ => criticalType⟩,
  ⟨"4.1.3-critical-subset", fun _ => criticalSubset⟩,
  ⟨"2.5-critical-refuse", criticalSupported⟩,
  ⟨"4.1.5-present", fun _ => createdAtPresent⟩,
  ⟨"4.1.5-type", fun _ => createdAtType⟩,
  ⟨"4.1.6-type", fun _ => updatedAtType⟩,
  ⟨"4.1.8-exclusive", fun _ => linkExclusive⟩,
  ⟨"4.1.8-from-type", fun _ => redactedFromType⟩,
  ⟨"4.1.8-from-hash", fun _ => redactedFromHash⟩,
  ⟨"4.1.9-from-uuid", fun _ => amendedFromUuid⟩,
  ⟨"4.1.9-from-hash", fun _ => amendedFromHash⟩,
  ⟨"4.1.8-renamed", fun _ => noRedacted⟩,
  ⟨"4.1.9-renamed", fun _ => noAmended⟩,
  ⟨"7.3.2-group-reserved", fun _ => groupReserved⟩,
  ⟨"4.1.10-type", fun _ => arrayType "sessions"⟩,
  ⟨"4.1.11-type", fun _ => arrayType "parties"⟩,
  ⟨"4.1.12-type", fun _ => arrayType "events"⟩,
  ⟨"4.1.13-type", fun _ => arrayType "dialog"⟩,
  ⟨"4.1.14-type", fun _ => arrayType "analysis"⟩,
  ⟨"4.1.15-type", fun _ => arrayType "attachments"⟩,
  ⟨"4.1.10-session-must", fun _ => sessionMust⟩,
  ⟨"4.2.3-range", fun _ => sessionParties⟩,
  ⟨"4.2.4-range", fun _ => sessionOriginator⟩,
  ⟨"4.2.6-type", fun _ => sessionRefsType⟩,
  ⟨"4.2.7-range", fun _ => sessionDialog⟩,
  ⟨"4.2.8-session", fun _ => sessionRefSession⟩,
  ⟨"4.2.8-type", fun _ => sessionRefType⟩,
  ⟨"4.3.1-type", fun _ => eventType⟩,
  ⟨"4.3.2-time", fun _ => eventTime⟩,
  ⟨"4.3.3-present", fun _ => eventCells "sessions"⟩,
  ⟨"4.3.3-single", fun _ => eventSessionsSingle⟩,
  ⟨"4.3.3-range", fun _ => eventRef .either "sessions" fun v => (sessions v).length⟩,
  ⟨"4.3.4-party", fun _ => eventCells "party"⟩,
  ⟨"4.3.4-range", fun _ => eventRef .one "party" fun v => (parties v).length⟩,
  ⟨"4.3.5-dialog", fun _ => eventCells "dialog"⟩,
  ⟨"4.3.5-range", fun _ => eventRef .one "dialog" fun v => (dialogs v).length⟩,
  ⟨"4.3.5-recording", fun _ => eventRecording⟩,
  ⟨"4.3.6-present", fun _ => eventCells "channel"⟩,
  ⟨"4.3.7-contributors", fun _ => eventCells "contributors"⟩,
  ⟨"4.3.7-range", fun _ => eventRef .nullable "contributors" fun v => (parties v).length⟩,
  ⟨"4.3.8-button", fun _ => eventCells "button"⟩,
  ⟨"4.3.9-transferee", fun _ => eventCells "transferee"⟩,
  ⟨"4.3.9-range", fun _ => eventRef .one "transferee" fun v => (parties v).length⟩,
  ⟨"4.3.10-target", fun _ => eventCells "transfer_target"⟩,
  ⟨"4.3.10-range", fun _ => eventRef .one "transfer_target" fun v => (parties v).length⟩,
  ⟨"4.3.11-consultation", fun _ => eventCells "consultation"⟩,
  ⟨"4.3.11-range", fun _ => eventRef .one "consultation" fun v => (sessions v).length⟩,
  ⟨"4.3.12-target-session", fun _ => eventCells "target_session"⟩,
  ⟨"4.3.12-range", fun _ => eventRef .one "target_session" fun v => (sessions v).length⟩,
  ⟨"4.5.1-empty", fun _ => dialogTypePresent⟩,
  ⟨"4.5.1-type", fun _ => dialogTypeString⟩,
  ⟨"4.5-removed-transfer", fun _ => noTransferDialog⟩,
  ⟨"4.5-removed-set", fun _ => noRecordingSet⟩,
  ⟨"4.5-removed-history", fun _ => noPartyHistory⟩,
  ⟨"4.5-removed-originator", fun _ => noDialogOriginator⟩,
  ⟨"4.5.4-range", fun _ => dialogParties⟩,
  ⟨"4.5.1-table5-x", fun _ => dialogIncompleteX⟩,
  ⟨"4.5.8-must", fun _ => dialogDisposition⟩,
  ⟨"4.6.3-party", fun _ => attachmentParty⟩,
  ⟨"4.6.3-range", fun _ => attachmentPartyRange⟩,
  ⟨"4.6.4-either", fun _ => attachmentEither⟩,
  ⟨"4.6.4-range", fun _ => attachmentDialog⟩,
  ⟨"4.6.5-range", fun _ => attachmentSession⟩,
  ⟨"4.7.2-range", fun _ => analysisDialog⟩,
  ⟨"4.7.3-range", fun _ => analysisSessions⟩,
  ⟨"4.7.4-range", fun _ => analysisAttachment⟩,
  ⟨"4.7.5-range", fun _ => analysisAnalysis⟩,
  ⟨"4.7.5-no-self", fun _ => analysisNoSelf⟩,
  ⟨"4.7.8-vendor", fun _ => analysisVendor⟩
]

/-- Whether `v` is a valid unsigned 0.5.0 vCon for a reader that supports
the extensions `supported`: it is in the unsigned form and nothing else
(§6.4), and it keeps every rule. -/
def valid05 (supported : List String) (v : Json) : Bool :=
  classify v == .one .unsigned && rules.all fun r => r.check supported v

/-- The ids of the rules `v` breaks, in the order of `rules`. -/
def violations (supported : List String) (v : Json) : List String :=
  (rules.filter fun r => !r.check supported v).map (·.id)

/-- The id of the first rule `v` breaks. -/
def firstViolation (supported : List String) (v : Json) : Option String :=
  (rules.find? fun r => !r.check supported v).map (·.id)

end VconCore05
