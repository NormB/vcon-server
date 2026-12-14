/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.Rules

/-!
# The 0.4.0 rules the migration rests on

`valid04` is not a full model of draft-ietf-vcon-vcon-core-04. It holds the
-04 statements that the migration of Appendix A.1 of -05 needs in order to
produce a valid 0.5.0 vCon, and no other: fewer hypotheses make the
migration theorem say more. Section numbers here are those of -04.

Where -04 and -05 state a rule in the same words, the -05 predicate of
`Rules` is used as it is.
-/

namespace VconCore05

/-- -04 §5.4: the unsigned markers are `parties`, `dialog`, `analysis` and
`attachments`; the body carries one of them and neither pair of the signed
and encrypted forms. -/
def form04 (v : Json) : Bool :=
  (v.has "parties" || v.has "dialog" || v.has "analysis" || v.has "attachments") &&
    !marked .signed v && !marked .encrypted v

/-- -04 §4.1.1: "the string MUST have the value: "0.4.0"". -/
def vcon04 (v : Json) : Bool := v.strIs "vcon" "0.4.0"

/-- -04 §4.1.8, §4.1.9: `redacted` and `amended` are mutually exclusive. -/
def link04Exclusive (v : Json) : Bool := !(v.has "redacted" && v.has "amended")

/-- -04 §4.1.8 (Redacted Object): a Redacted Object has `type: "String"`. -/
def redacted04Type (v : Json) : Bool :=
  match v.get? "redacted" with
  | none => true
  | some r => r.isObj && r.hasStr "type"

/-- -04 §4.1.8 (Redacted Object): "content_hash MUST be included if url is provided." -/
def redacted04Hash (v : Json) : Bool :=
  match v.get? "redacted" with
  | none => true
  | some r => !r.has "url" || r.has "content_hash"

/-- -04 §4.1.9 (Amended Object): `uuid: "String" (optional if external reference
provided)`. -/
def amended04Uuid (v : Json) : Bool :=
  match v.get? "amended" with
  | none => true
  | some a => a.isObj && (a.has "uuid" || a.has "url")

/-- -04 §4.1.9 (Amended Object): "content_hash MUST be provided if url is provided." -/
def amended04Hash (v : Json) : Bool :=
  match v.get? "amended" with
  | none => true
  | some a => !a.has "url" || a.has "content_hash"

/-- -04 §4.3.1: `type: "String"`, M in every column of Table 1. -/
def dialog04Type (v : Json) : Bool := (dialogs v).all fun d => d.hasStr "type"

/-- -04 §4.3.5: `originator: "UnsignedInt"`, "the index into the parties
Objects Array". -/
def dialog04Originator (v : Json) : Bool :=
  (dialogs v).all fun d => refOk .one (parties v).length d "originator"

/-- -04 §4.3.13 (Party_History Object): the `event` of a Party_History Object "MUST be one of"
the eight tokens, and `button` is "required for keydown and keyup
events". -/
def history04Event (ph : Json) : Bool :=
  match ph.get? "event" with
  | some (.str t) => partyEventTypes.contains t || (keyEventTypes.contains t && ph.has "button")
  | _ => false

/-- -04 §4.3.13, §4.3.13 (Party_History Object): `party_history` is an array of Party_History
Objects, each with `party` (an index into parties), `time` (a Date) and
`event`. -/
def dialog04History (v : Json) : Bool :=
  (dialogs v).all fun d =>
    d.objArrOrAbsent "party_history" &&
    (d.items "party_history").all fun ph =>
      ph.has "party" && refOk .one (parties v).length ph "party" && ph.hasStr "time" &&
        history04Event ph

/-- -04 §4.3.14: `transferee`, `transferor` and `transfer_target` are
indices into the parties array; `original`, `consultation` and
`target_dialog` are indices into the dialog array. -/
def dialog04Transfer (v : Json) : Bool :=
  (dialogs v).all fun d =>
    refOk .one (parties v).length d "transferee" &&
    refOk .one (parties v).length d "transferor" &&
    refOk .one (parties v).length d "transfer_target" &&
    refOk .one (dialogs v).length d "original" &&
    refOk .one (dialogs v).length d "consultation" &&
    refOk .one (dialogs v).length d "target_dialog"

/-- -04 §4.3.6: `recordings: "UnsignedInt[]"`, "the indices of all recording
Dialog Objects that are part of the recording-set". -/
def dialog04Recordings (v : Json) : Bool :=
  (dialogs v).all fun d => refOk .many (dialogs v).length d "recordings"

/-- -04 Table 1, the X cells of the `incomplete` column that -05 keeps. -/
def incomplete04Forbidden : List String :=
  ["mediatype", "filename", "body", "encoding", "url", "content_hash", "message_id"]

def dialog04IncompleteX (v : Json) : Bool :=
  (dialogs v).all fun d =>
    !d.strIs "type" "incomplete" || incomplete04Forbidden.all fun m => !d.has m

/-- -04 §4.4.4: `dialog: "UnsignedInt"`, with no "(optional)" mark. -/
def attachment04Dialog (v : Json) : Bool := (attachments v).all fun a => a.has "dialog"

/-- Whether `v` keeps the 0.4.0 rules the migration rests on, for a reader
that supports the extensions `supported`. -/
def valid04 (supported : List String) (v : Json) : Bool :=
  form04 v && vcon04 v &&
  uuidPresent v && uuidType v && extensionsType v && criticalType v &&
  criticalSupported supported v &&
  createdAtPresent v && createdAtType v && updatedAtType v &&
  link04Exclusive v && redacted04Type v && redacted04Hash v &&
  amended04Uuid v && amended04Hash v &&
  arrayType "parties" v && arrayType "dialog" v && arrayType "analysis" v &&
  arrayType "attachments" v &&
  dialog04Type v && dialogParties v && dialog04Originator v && dialog04History v &&
  dialog04Transfer v && dialog04Recordings v && dialog04IncompleteX v &&
  dialogDisposition v &&
  attachmentParty v && attachmentPartyRange v && attachment04Dialog v &&
  attachmentDialog v &&
  analysisDialog v && analysisAttachment v && analysisVendor v

/-- The same, as a proposition with one named field for each rule. -/
structure Valid04 (supported : List String) (v : Json) : Prop where
  form : form04 v = true
  vcon : vcon04 v = true
  uuidPresent : uuidPresent v = true
  uuidType : uuidType v = true
  extensionsType : extensionsType v = true
  criticalType : criticalType v = true
  criticalSupported : criticalSupported supported v = true
  createdAtPresent : createdAtPresent v = true
  createdAtType : createdAtType v = true
  updatedAtType : updatedAtType v = true
  linkExclusive : link04Exclusive v = true
  redactedType : redacted04Type v = true
  redactedHash : redacted04Hash v = true
  amendedUuid : amended04Uuid v = true
  amendedHash : amended04Hash v = true
  partiesType : arrayType "parties" v = true
  dialogType : arrayType "dialog" v = true
  analysisType : arrayType "analysis" v = true
  attachmentsType : arrayType "attachments" v = true
  dialogTypeStr : dialog04Type v = true
  dialogParties : dialogParties v = true
  dialogOriginator : dialog04Originator v = true
  dialogHistory : dialog04History v = true
  dialogTransfer : dialog04Transfer v = true
  dialogRecordings : dialog04Recordings v = true
  dialogIncompleteX : dialog04IncompleteX v = true
  dialogDisposition : dialogDisposition v = true
  attachmentParty : attachmentParty v = true
  attachmentPartyRange : attachmentPartyRange v = true
  attachmentHasDialog : attachment04Dialog v = true
  attachmentDialog : attachmentDialog v = true
  analysisDialog : analysisDialog v = true
  analysisAttachment : analysisAttachment v = true
  analysisVendor : analysisVendor v = true

theorem valid04_iff (supported : List String) (v : Json) :
    valid04 supported v = true ↔ Valid04 supported v := by
  constructor
  · intro h
    simp only [valid04, Bool.and_eq_true] at h
    obtain ⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨h1, h2⟩, h3⟩, h4⟩, h5⟩, h6⟩, h7⟩, h8⟩, h9⟩, h10⟩, h11⟩, h12⟩,
      h13⟩, h14⟩, h15⟩, h16⟩, h17⟩, h18⟩, h19⟩, h20⟩, h21⟩, h22⟩, h23⟩, h24⟩, h25⟩, h26⟩, h27⟩,
      h28⟩, h29⟩, h30⟩, h31⟩, h32⟩, h33⟩, h34⟩ := h
    exact ⟨h1, h2, h3, h4, h5, h6, h7, h8, h9, h10, h11, h12, h13, h14, h15, h16, h17, h18,
      h19, h20, h21, h22, h23, h24, h25, h26, h27, h28, h29, h30, h31, h32, h33, h34⟩
  · intro h
    simp only [valid04, Bool.and_eq_true]
    exact ⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨h.1, h.2⟩, h.3⟩, h.4⟩, h.5⟩, h.6⟩, h.7⟩, h.8⟩, h.9⟩,
      h.10⟩, h.11⟩, h.12⟩, h.13⟩, h.14⟩, h.15⟩, h.16⟩, h.17⟩, h.18⟩, h.19⟩, h.20⟩, h.21⟩,
      h.22⟩, h.23⟩, h.24⟩, h.25⟩, h.26⟩, h.27⟩, h.28⟩, h.29⟩, h.30⟩, h.31⟩, h.32⟩, h.33⟩,
      h.34⟩

end VconCore05
