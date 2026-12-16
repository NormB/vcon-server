/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.Rules
import VconCore05.Text

/-!
# The rules on syntax, content, parties and redaction

`Rules` holds the structural rules of an unsigned 0.5.0 vCon, and
`Theorems` and `MigrateProof` are about those. This module adds the rules of
draft-ietf-vcon-vcon-core-05 on what `Rules` does not read: the syntax of a
Date, a UUID, a Mediatype, a ContentHash, an HTTPS URL and a DID (`Text`);
inline and external content (§2.3, §2.4) with the hash of an inline file;
the members of a Party Object (§4.4); the types of the members that hold no
index; the channels of a recording (§4.3.6); `redacted_strings` (§4.1.16,
§4.8) and the Redacted_segments Object (§4.5.12).

`allRules` is every rule, in the order of the draft: each rule here is placed
after the rule of `rules` that `Extra.after` names. `validAll` is their
conjunction for a body in the unsigned form, and it is what the oracle
judges. `validAll_valid05` says a vCon that keeps every rule keeps the
structural ones, so each theorem about `valid05` holds for it.

Numbers are integers (see `Json`): a `duration`, an UnsignedInt or an
UnsignedFloat (§2.2), is modelled as a number that is not negative, and a
fraction is not written.

Not modelled: every SHOULD, `__REDACTED_REF_` references inside Strings
(§4.1.16 refuses no vCon for one: a reference without an entry is text), the
file at a `url`, the hash algorithms other than SHA-512, and the signed and
encrypted forms beyond their markers.
-/

namespace VconCore05

/-! ## Shared readings -/

/-- A Date member: absent, or a String that is a Date. A value of another
type is refused here where no other rule gives the member a type. -/
def dateOrAbsent (o : Json) (k : String) : Bool :=
  match o.get? k with
  | none => true
  | some (.str s) => isDate s
  | some _ => false

/-- A Date member that another rule holds to a String: only a String is
read. -/
def strDate (o : Json) (k : String) : Bool :=
  match o.get? k with
  | some (.str s) => isDate s
  | _ => true

/-- Each member named in `ks` is absent or a String. -/
def strsOrAbsent (ks : List String) (o : Json) : Bool := ks.all o.strOrAbsent

/-- §2.3: an Object "contain[s] a file or data inline" when it has a `body`
that is neither null nor the empty String (§2.2: "Objects or arrays with no
or null values MAY be excluded"; §2.3.2: "If the body parameter is provided
and is not an empty string"). -/
def isInline (o : Json) : Bool :=
  match o.get? "body" with
  | none => false
  | some .null => false
  | some (.str s) => s != ""
  | some _ => true

/-- The Objects that hold content: Dialog, Attachment and Analysis Objects
(§4.5.7, §4.6.8, §4.7.11). -/
def contentObjs (v : Json) : List Json := dialogs v ++ attachments v ++ analyses v

/-- The Objects that refer to a prior vCon (§4.1.8, §4.1.9). -/
def linkObjs (v : Json) : List Json :=
  (v.get? "redacted_from").toList ++ (v.get? "amended_from").toList

/-! ## §4.1 The top-level object -/

/-- §4.1.2: "The [UUID] for the vCon": a `uuid` that is a String has the
text form of RFC 9562. -/
def uuidSyntax (v : Json) : Bool :=
  match v.get? "uuid" with
  | some (.str s) => isUuid s
  | _ => true

/-- §4.1.5, §2.2: `created_at: "Date"`. -/
def createdAtDate (v : Json) : Bool := strDate v "created_at"

/-- §4.1.6, §2.2: `updated_at: "Date"`. -/
def updatedAtDate (v : Json) : Bool := strDate v "updated_at"

/-- §4.1.7: `subject: "String"`. -/
def subjectType (v : Json) : Bool := v.strOrAbsent "subject"

/-- §4.1.16: `redacted_strings: "Redacted_string[]"`. -/
def redactedStringsType (v : Json) : Bool := v.objArrOrAbsent "redacted_strings"

/-- §4.5.1: the Dialog Object types this document defines. -/
def dialogTypes : List String := ["recording", "text", "incomplete"]

/-- §4.5.8: the dispositions this document defines. -/
def dispositions : List String :=
  ["no-answer", "congestion", "failed", "busy", "hung-up", "voicemail-no-message"]

/-- §4.2.8 (type): the Session_Reference types this document defines. -/
def relations : List String := ["child", "peer", "precursor", "breakout"]

/-- §2.3.2: the encodings this document defines. -/
def encodings : List String := ["base64url", "json", "none"]

/-- A String member whose value is one of `known`, or a member that is not a
String. -/
def tokenIn (known : List String) (o : Json) (k : String) : Bool :=
  match o.get? k with
  | some (.str t) => known.contains t
  | _ => true

/-- §4.1.3: "The extensions parameter MUST contain the list of names of all
vCon extensions which define any parameters, Objects or parameter values
used in the vCon that are not defined in this core vCon schema document."
The values the draft closes with "one of the following ... or a value
defined in a vCon extension" are a Dialog Object's `type` (§4.5.1) and
`disposition` (§4.5.8), an Event Object's `type` (§4.3.1), a
Session_Reference's `type` (§4.2.8) and an `encoding` (§2.3.2): when one
is not the draft's, an extension defines it, so `extensions` names one. The
two Dialog Object types 0.5.0 removed are refused by `noTransferDialog` and
`noRecordingSet` and are not counted here. Which extension defines a value,
and members no draft defines, cannot be told from the vCon. -/
def valuesNeedExtensions (v : Json) : Bool :=
  !(v.names "extensions").isEmpty ||
  (((dialogs v).all fun d =>
      tokenIn (dialogTypes ++ ["transfer", "recording-set"]) d "type" &&
        tokenIn dispositions d "disposition") &&
    ((events v).all fun e => !e.hasStr "type" || isCore e) &&
    ((sessions v).all fun s => (s.items "sessions").all fun r => tokenIn relations r "type") &&
    ((contentObjs v).all fun o => tokenIn encodings o "encoding"))

/-! ## §4.2 Session Object -/

/-- §4.2.1: `start: "Date"`. -/
def sessionStart (v : Json) : Bool := (sessions v).all fun s => dateOrAbsent s "start"

/-- §4.2.2, §4.5.3: `duration: "UnsignedInt" | "UnsignedFloat"`, a number
that is not negative. -/
def durationOk (o : Json) : Bool :=
  match o.get? "duration" with
  | none => true
  | some (.num n) => 0 ≤ n
  | some _ => false

def sessionDuration (v : Json) : Bool := (sessions v).all durationOk

/-- §2.2 SessionId: "An object with the String parameters: "local" and
"remote"". §4.5.9: "Parties which do not have a [SESSION-ID] ... MUST have
an empty object ({})", and "the SessionId Object will not have values for
both the local and remote parameters in some conferencing situations": so
each half is a String where it is present. -/
def isSessionId (j : Json) : Bool :=
  j.isObj && j.strOrAbsent "local" && j.strOrAbsent "remote"

/-- §4.2.5: `session_id: "SessionId"`, "a single SessionId Object". -/
def sessionSessionId (v : Json) : Bool :=
  (sessions v).all fun s =>
    match s.get? "session_id" with
    | none => true
    | some j => isSessionId j

/-- §4.2.8 (description): `description: "String"`. -/
def sessionRefDescription (v : Json) : Bool :=
  (sessions v).all fun s => (s.items "sessions").all fun r => r.strOrAbsent "description"

/-! ## §4.3 Event Object -/

/-- §4.3.2, §2.2: `time: "Date"`. -/
def eventTimeDate (v : Json) : Bool := (events v).all fun e => strDate e "time"

/-- §4.3.6: "The channel index corresponds to the index of the channel in
the parties parameter of that Dialog Object": the number of channels of a
recording is the length of its `parties` array, or one when `parties` is a
single index. A Dialog Object with no such `parties` has no known count. -/
def channelsOf (d : Json) : Option Nat :=
  match d.get? "parties" with
  | some (.arr xs) => some xs.length
  | some (.num (.ofNat _)) => some 1
  | _ => none

/-- §4.3.6: `channel: "UnsignedInt"`; "The value MUST be less than the
number of channels in the recording. For a single channel recording, the
value MUST be 0." -/
def eventChannel (v : Json) : Bool :=
  (events v).all fun e => kindOf e != .channelContributors ||
    match e.get? "channel" with
    | none => true
    | some (.num (.ofNat c)) =>
      (match (refs .one e "dialog").head? with
       | some i =>
         (match (dialogs v)[i]? with
          | some d => (match channelsOf d with
            | some n => decide (c < n)
            | none => true)
          | none => true)
       | none => true)
    | some _ => false

/-- §4.3.8: `button: "String"`. -/
def eventButtonType (v : Json) : Bool := (events v).all fun e => e.strOrAbsent "button"

/-! ## §4.4 Party Object -/

/-- §4.4.1 to §4.4.8, §4.4.10 to §4.4.13: the Party Object parameters of
type String. -/
def partyStrings : List String :=
  ["tel", "sip", "stir", "mailto", "name", "did", "validation", "gmlpos", "uuid", "type", "org",
   "dept"]

def partyTypes (v : Json) : Bool := (parties v).all (strsOrAbsent partyStrings)

/-- §4.4.6: "The value of the did parameter MUST be a valid DID URI". -/
def partyDid (v : Json) : Bool :=
  (parties v).all fun p =>
    match p.get? "did" with
    | some (.str s) => isDid s
    | _ => true

/-- §4.4.9: a Civicaddress Object: "The values of all of these parameters
are of type String. Note that the parameter names MUST be in lower case". -/
def partyCivic (v : Json) : Bool :=
  (parties v).all fun p =>
    match p.get? "civicaddress" with
    | none => true
    | some (.obj kvs) => kvs.all fun kv => kv.2.isStr && !kv.1.toList.any Char.isUpper
    | some _ => false

/-! ## §4.5 Dialog Object -/

/-- §4.5.2: `start: "Date"`. -/
def dialogStart (v : Json) : Bool := (dialogs v).all fun d => dateOrAbsent d "start"

/-- §4.5.3: `duration`. -/
def dialogDuration (v : Json) : Bool := (dialogs v).all durationOk

/-- §4.5.5: "The mediatype parameter MUST be provided for inline dialog
files". Read for the types with Dialog Content this document defines; an
`incomplete` Dialog Object has none (Table 5). -/
def dialogInlineMediatype (v : Json) : Bool :=
  (dialogs v).all fun d =>
    !(isInline d && !d.has "mediatype" &&
      (d.strIs "type" "recording" || d.strIs "type" "text"))

/-- §4.5.9: `session_id: "SessionId" | "SessionId[]" | ("SessionId" |
"SessionId[]")[]`; "the array structure of the session_id objects MUST
correlate to the array structure of the Dialog Object's parties index
array".
**Stricter reading**: "correlate" is read entry for entry: an array of
SessionId Objects needs a `parties` array of the same length, with an array
of as many SessionId Objects where `parties` has an array, and one SessionId
Object where it has an index or null. -/
def sessionIdsFollow (ids : Json) (ps : Option Json) : Bool :=
  match ids with
  | .arr xs =>
    (match ps with
     | some (.arr chans) =>
       xs.length == chans.length && (List.zip xs chans).all fun xc =>
         match xc.1, xc.2 with
         | .arr mixed, .arr mix => mixed.length == mix.length && mixed.all isSessionId
         | .arr _, _ => false
         | _, .arr _ => false
         | one, _ => isSessionId one
     | _ => false)
  | one => isSessionId one

def dialogSessionId (v : Json) : Bool :=
  (dialogs v).all fun d =>
    match d.get? "session_id" with
    | none => true
    | some ids => sessionIdsFollow ids (d.get? "parties")

/-- §4.5.12: `redacted_segments: "Redacted_segments[]"`. -/
def segmentsType (v : Json) : Bool := (dialogs v).all fun d => d.objArrOrAbsent "redacted_segments"

/-- The Redacted_segments Objects of a vCon. -/
def segments (v : Json) : List Json := (dialogs v).flatMap fun d => d.items "redacted_segments"

/-- §4.5.12 (Redacted_segments Object): `start: "Date" (required)`, `end: "Date" (required)`. -/
def segmentMembers (v : Json) : Bool := (segments v).all fun g => g.has "start" && g.has "end"

/-- §4.5.12 (Redacted_segments Object), §2.2: `start` and `end` are Dates. -/
def segmentDates (v : Json) : Bool :=
  (segments v).all fun g => dateOrAbsent g "start" && dateOrAbsent g "end"

/-- §4.5.12 (Redacted_segments Object): `parties: "UnsignedInt[]"`, "indices into the parties Object
array". -/
def segmentParties (v : Json) : Bool :=
  (segments v).all fun g => refOk .many (parties v).length g "parties"

/-- §4.5.6, §4.5.8, §4.5.10, §4.5.11: the Dialog Object parameters of type
String that no other rule reads. -/
def dialogTypesOk (v : Json) : Bool :=
  (dialogs v).all (strsOrAbsent ["filename", "application", "message_id", "disposition"])

/-! ## §4.6 Attachment Object, §4.7 Analysis Object -/

/-- §4.6.2: `start: "Date"`. -/
def attachmentStart (v : Json) : Bool := (attachments v).all fun a => dateOrAbsent a "start"

/-- §4.6.6: "The mediatype parameter MUST be provided for inline attachment
files". -/
def attachmentInlineMediatype (v : Json) : Bool :=
  (attachments v).all fun a => !(isInline a && !a.has "mediatype")

/-- §4.6.1, §4.6.7: `purpose` and `filename` are Strings. -/
def attachmentTypes (v : Json) : Bool := (attachments v).all (strsOrAbsent ["purpose", "filename"])

/-- §4.7.1, §4.7.7, §4.7.9, §4.7.10: `type`, `filename`, `product` and
`schema` are Strings. -/
def analysisTypes (v : Json) : Bool :=
  (analyses v).all (strsOrAbsent ["type", "filename", "product", "schema"])

/-! ## §4.8 Redacted_string Object -/

/-- §4.8.1: `ref: "UnsignedInt" (required)`; "This is always between 1 and
99999." -/
def redactedRef? (r : Json) : Option Nat :=
  match r.get? "ref" with
  | some (.num (.ofNat n)) => if 1 ≤ n && n ≤ 99999 then some n else none
  | _ => none

def redactedStrings (v : Json) : List Json := v.items "redacted_strings"

def redactedRefs (v : Json) : Bool := (redactedStrings v).all fun r => (redactedRef? r).isSome

def noDup : List Nat → Bool
  | [] => true
  | x :: r => !r.contains x && noDup r

/-- §4.1.16: the `ref` is "a positive integer which uniquely identifies the
substring that was replaced", and "A single vCon MUST NOT have more than
99999 such substrings redacted".
**Stricter reading**: "uniquely identifies" is read as: no two entries have
one `ref`. With `redactedRefs` this bounds the array at 99999 entries. -/
def redactedRefsUnique (v : Json) : Bool := noDup ((redactedStrings v).filterMap redactedRef?)

/-- §4.8.2, §4.8.3: `type: "String"`, `orig: "String"`. -/
def redactedTypes (v : Json) : Bool := (redactedStrings v).all (strsOrAbsent ["type", "orig"])

/-! ## §2.2 to §2.4 Inline and external content -/

/-- §2.2: a `mediatype` is a Mediatype. -/
def mediatypes (v : Json) : Bool :=
  (contentObjs v).all fun o =>
    match o.get? "mediatype" with
    | none => true
    | some (.str s) => isMediatype s
    | some _ => false

/-- §2.4.2: `content_hash: "ContentHash" | "ContentHash[]"`, "a single token
or an array of tokens". An empty array holds no hash and is refused. -/
def hashValue (j : Json) : Bool :=
  match j with
  | .str s => isHashToken s
  | .arr xs => !xs.isEmpty && xs.all fun
    | .str s => isHashToken s
    | _ => false
  | _ => false

def contentHashes (v : Json) : Bool :=
  (contentObjs v ++ linkObjs v).all fun o =>
    match o.get? "content_hash" with
    | none => true
    | some j => hashValue j

/-- §2.3.2: "If the body parameter is provided and is not an empty string,
the encoding parameter MUST be provided"; `encoding: "String"`. -/
def encodingPresent (v : Json) : Bool :=
  (contentObjs v).all fun o =>
    match o.get? "encoding" with
    | none => !isInline o
    | some e => e.isStr

/-- §2.3.2: under `base64url` the body is "the string value" of the
Base64Url encoding; under `none` it is "a valid JSON string". Under `json`
it is any JSON value. -/
def bodyFits (v : Json) : Bool :=
  (contentObjs v).all fun o =>
    match o.get? "body" with
    | none => true
    | some b =>
      if o.strIs "encoding" "base64url" then
        (match b with
         | .str s => isBase64url s.toList
         | _ => false)
      else if o.strIs "encoding" "none" then b.isStr
      else true

/-- §2.4: "Objects that refer to a file which is externally stored from the
vCon MUST have the parameters: url, content_hash." -/
def urlHash (v : Json) : Bool :=
  (contentObjs v).all fun o => !o.has "url" || o.has "content_hash"

/-- §2.4.1: "url: "String"", "the [HTTPS] URL". -/
def urlsHttps (v : Json) : Bool :=
  (contentObjs v ++ linkObjs v).all fun o =>
    match o.get? "url" with
    | none => true
    | some (.str s) => isHttps s
    | some _ => false

/-- The bytes of an inline file: the decoded bytes under `base64url`, the
UTF-8 bytes of the String under `none`. A body under `json` has no bytes the
draft names, and neither has one that does not decode. -/
def inlineBytes (o : Json) : Option (List UInt8) :=
  match o.get? "body" with
  | some (.str s) =>
    if o.strIs "encoding" "base64url" then b64Decode s.toList
    else if o.strIs "encoding" "none" then some s.toUTF8.toList
    else none
  | _ => none

/-- §2.2 ContentHash, §2.4.2: the digest is that of "the body of the content
at the given url". An Object with a `url` is not read here: its hash is the
hash of that file, which the model does not have.
**Stricter reading**: the draft defines the hash for an externally
referenced file only. A `content_hash` beside an inline file and no `url`
can be the hash of nothing but that file, so it is held to be its SHA-512
digest; a token of another algorithm is not compared. -/
def inlineHashOk (v : Json) : Bool :=
  (contentObjs v).all fun o =>
    match o.get? "content_hash" with
    | none => true
    | some h =>
      o.has "url" || !isInline o ||
      (match inlineBytes o with
       | none => true
       | some bytes =>
         let tokens := match h with
           | .arr xs => xs
           | t => [t]
         tokens.all fun
           | .str t =>
             (match hashParts? t with
              | some (alg, claimed) =>
                alg != "sha512".toList || b64Encode (sha512 bytes) == claimed
              | none => true)
           | _ => true)

/-! ## Every rule -/

/-- A rule of this module and the id of the rule of `rules` it follows in
the order of the draft. -/
structure Extra where
  after : String
  rule : Rule

def extraRules : List Extra := [
  ⟨"4.1.2-type", "4.1.2-uuid-syntax", fun _ => uuidSyntax⟩,
  ⟨"4.1.5-type", "4.1.5-date", fun _ => createdAtDate⟩,
  ⟨"4.1.6-type", "4.1.6-date", fun _ => updatedAtDate⟩,
  ⟨"4.1.6-type", "4.1.7-type", fun _ => subjectType⟩,
  ⟨"4.1.15-type", "4.1.16-type", fun _ => redactedStringsType⟩,
  ⟨"4.1.10-session-must", "4.1.3-present", fun _ => valuesNeedExtensions⟩,
  ⟨"4.1.10-session-must", "4.2.1-date", fun _ => sessionStart⟩,
  ⟨"4.1.10-session-must", "4.2.2-duration", fun _ => sessionDuration⟩,
  ⟨"4.2.4-range", "4.2.5-session-id", fun _ => sessionSessionId⟩,
  ⟨"4.2.8-type", "4.2.8-description", fun _ => sessionRefDescription⟩,
  ⟨"4.3.2-time", "4.3.2-date", fun _ => eventTimeDate⟩,
  ⟨"4.3.6-present", "4.3.6-range", fun _ => eventChannel⟩,
  ⟨"4.3.8-button", "4.3.8-type", fun _ => eventButtonType⟩,
  ⟨"4.3.12-range", "4.4-types", fun _ => partyTypes⟩,
  ⟨"4.3.12-range", "4.4.6-did", fun _ => partyDid⟩,
  ⟨"4.3.12-range", "4.4.9-civic", fun _ => partyCivic⟩,
  ⟨"4.5-removed-originator", "4.5.2-date", fun _ => dialogStart⟩,
  ⟨"4.5-removed-originator", "4.5.3-duration", fun _ => dialogDuration⟩,
  ⟨"4.5.1-table5-x", "4.5.5-inline", fun _ => dialogInlineMediatype⟩,
  ⟨"4.5.8-must", "4.5.9-session-id", fun _ => dialogSessionId⟩,
  ⟨"4.5.8-must", "4.5.12-type", fun _ => segmentsType⟩,
  ⟨"4.5.8-must", "4.5.12-members", fun _ => segmentMembers⟩,
  ⟨"4.5.8-must", "4.5.12-date", fun _ => segmentDates⟩,
  ⟨"4.5.8-must", "4.5.12-range", fun _ => segmentParties⟩,
  ⟨"4.5.8-must", "4.5-types", fun _ => dialogTypesOk⟩,
  ⟨"4.5.8-must", "4.6.2-date", fun _ => attachmentStart⟩,
  ⟨"4.6.5-range", "4.6.6-inline", fun _ => attachmentInlineMediatype⟩,
  ⟨"4.6.5-range", "4.6-types", fun _ => attachmentTypes⟩,
  ⟨"4.7.8-vendor", "4.7-types", fun _ => analysisTypes⟩,
  ⟨"4.7.8-vendor", "4.8.1-ref", fun _ => redactedRefs⟩,
  ⟨"4.7.8-vendor", "4.8.1-unique", fun _ => redactedRefsUnique⟩,
  ⟨"4.7.8-vendor", "4.8-types", fun _ => redactedTypes⟩,
  ⟨"4.7.8-vendor", "2.2-mediatype", fun _ => mediatypes⟩,
  ⟨"4.7.8-vendor", "2.2-content-hash", fun _ => contentHashes⟩,
  ⟨"4.7.8-vendor", "2.3.2-encoding", fun _ => encodingPresent⟩,
  ⟨"4.7.8-vendor", "2.3.2-body", fun _ => bodyFits⟩,
  ⟨"4.7.8-vendor", "2.4-content-hash", fun _ => urlHash⟩,
  ⟨"4.7.8-vendor", "2.4.1-https", fun _ => urlsHttps⟩,
  ⟨"4.7.8-vendor", "2.4.2-inline", fun _ => inlineHashOk⟩
]

/-- The rules of this module that follow the rule `id`. -/
def extrasAfter (id : String) : List Rule :=
  (extraRules.filter fun e => e.after == id).map (·.rule)

/-- Every rule of an unsigned 0.5.0 vCon the model states, in the order of
the draft: each rule of `rules`, then the rules of this module that follow
it. -/
def allRules : List Rule := rules.flatMap fun r => r :: extrasAfter r.id

/-- Whether `v` is a valid unsigned 0.5.0 vCon by every rule the model
states. -/
def validAll (supported : List String) (v : Json) : Bool :=
  classify v == .one .unsigned && allRules.all fun r => r.check supported v

/-- The ids of the rules of `allRules` that `v` breaks, in order. -/
def violationsAll (supported : List String) (v : Json) : List String :=
  (allRules.filter fun r => !r.check supported v).map (·.id)

/-! ## What is proved -/

/-- Every structural rule is one of `allRules`. -/
theorem mem_allRules_of_mem_rules {r : Rule} (h : r ∈ rules) : r ∈ allRules := by
  unfold allRules
  rw [List.mem_flatMap]
  exact ⟨r, h, List.mem_cons_self⟩

/-- Every rule of this module whose anchor is a rule of `rules` is one of
`allRules`. -/
theorem mem_allRules_of_extra {e : Extra} (he : e ∈ extraRules) {r : Rule} (hr : r ∈ rules)
    (ha : e.after = r.id) : e.rule ∈ allRules := by
  unfold allRules
  rw [List.mem_flatMap]
  refine ⟨r, hr, List.mem_cons_of_mem _ ?_⟩
  unfold extrasAfter
  rw [List.mem_map]
  refine ⟨e, ?_, rfl⟩
  rw [List.mem_filter]
  exact ⟨he, by simp [ha]⟩

/-- A vCon is valid by every rule exactly when it is in the unsigned form
and keeps each rule of `allRules`. -/
theorem validAll_iff (supported : List String) (v : Json) :
    validAll supported v = true ↔
      classify v = .one .unsigned ∧ ∀ r ∈ allRules, r.check supported v = true := by
  simp [validAll, List.all_eq_true]

/-- A vCon that keeps every rule keeps the structural rules: each theorem
about `valid05` holds for it. -/
theorem validAll_valid05 {supported : List String} {v : Json}
    (h : validAll supported v = true) : valid05 supported v = true := by
  obtain ⟨hf, hr⟩ := (validAll_iff supported v).mp h
  simp only [valid05, Bool.and_eq_true, List.all_eq_true]
  exact ⟨by simp [hf], fun r hm => hr r (mem_allRules_of_mem_rules hm)⟩

/-- The oracle's list of broken rules is empty exactly when every rule
holds. -/
theorem violationsAll_nil_iff (supported : List String) (v : Json) :
    violationsAll supported v = [] ↔ ∀ r ∈ allRules, r.check supported v = true := by
  simp [violationsAll, List.filter_eq_nil_iff]

/-- A valid vCon breaks no rule, and a vCon in the unsigned form that breaks
no rule is valid. -/
theorem validAll_iff_no_violation (supported : List String) (v : Json) :
    validAll supported v = true ↔
      classify v = .one .unsigned ∧ violationsAll supported v = [] := by
  rw [validAll_iff, violationsAll_nil_iff]

/-- `noDup` says what its name says. -/
theorem noDup_spec {l : List Nat} (h : noDup l = true) : l.Nodup := by
  induction l with
  | nil => exact List.nodup_nil
  | cons x r ih =>
    simp only [noDup, Bool.and_eq_true, Bool.not_eq_true', List.contains_eq_mem,
      decide_eq_false_iff_not] at h
    exact List.nodup_cons.mpr ⟨h.1, ih h.2⟩

end VconCore05
