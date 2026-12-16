/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.More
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
* `mutationVectors`: twelve valid vCons, and every vCon one edit away from
  one of them. An edit removes a member, replaces a member's value with one
  of `aliens`, adds a member named in `extraNames` to an object, or drops or
  appends an element of an array;
* `syntaxVectors`: Strings that are and are not a Date, a UUID, a Mediatype,
  a ContentHash, an HTTPS URL and a DID, each in a member of that form;
  inline files with and without the hash of their bytes; SessionId values
  against the `parties` of their Dialog Object; `redacted_strings` with
  `ref` values at and past the bounds; and values of an extension with and
  without an entry in `extensions`.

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
  ("extensions", a [s "x-supported"]),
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
    ("content_hash", s "sha512-eA")]),
  ("parties", a [])])

def baseAmended : Json := o (top ++ [
  ("amended_from", o [("url", s "https://h/v"), ("content_hash", s "sha512-eA")]),
  ("parties", a [o []])])

/-- The ContentHash of the five bytes `hello`, by the model's SHA-512. -/
def hello : Json := s (sha512Token "hello".toUTF8.toList)

/-- The ContentHash of other bytes. -/
def other : Json := s (sha512Token "other".toUTF8.toList)

def baseParty : Json := o (top ++ [
  ("parties", a [
    o [("tel", s "+12025550100"), ("sip", s "sip:a@example.com"), ("stir", s "x"),
       ("mailto", s "mailto:a@example.com"), ("name", s "n"), ("did", s "did:example:123"),
       ("validation", s "v"), ("gmlpos", s "1 2"),
       ("civicaddress", o [("country", s "US"), ("a1", s "NY")]), ("uuid", s "u"),
       ("type", s "person")],
    o []])])

def baseInlineText : Json := o (top ++ [
  ("parties", a [o []]),
  ("sessions", a [
    o [("start", date), ("duration", n 3), ("dialog", a [n 0]),
       ("session_id", o [("local", s "l"), ("remote", s "r")]),
       ("sessions", a [o [("session", n 0), ("type", s "peer"), ("description", s "d")]])]]),
  ("dialog", a [
    o [("type", s "text"), ("start", date), ("duration", n 0), ("parties", n 0),
       ("mediatype", s "text/plain"), ("body", s "hello"), ("encoding", s "none"),
       ("content_hash", hello), ("filename", s "f"), ("message_id", s "m"),
       ("application", s "a"), ("session_id", o [])]])])

def baseInlineRecording : Json := o (top ++ [
  ("parties", a [o [], o []]),
  ("sessions", a [o [("dialog", a [n 0])]]),
  ("dialog", a [
    o [("type", s "recording"), ("parties", a [n 0, a [n 0, n 1]]),
       ("mediatype", s "audio/x-wav; rate=8000"), ("body", s "aGVsbG8"),
       ("encoding", s "base64url"), ("content_hash", a [hello]),
       ("session_id", a [o [("local", s "l")], a [o [], o []]]),
       ("redacted_segments", a [o [("start", date), ("end", date), ("parties", a [n 1])]])]])])

def baseExternal : Json := o (top ++ [
  ("parties", a [o []]),
  ("sessions", a [o [("dialog", a [n 0])]]),
  ("dialog", a [
    o [("type", s "recording"), ("parties", n 0), ("url", s "https://h/v"),
       ("content_hash", hello)]]),
  ("attachments", a [
    o [("party", n 0), ("dialog", n 0), ("start", date), ("purpose", s "p"), ("filename", s "f"),
       ("mediatype", s "application/json"), ("body", o [("k", n 1)]), ("encoding", s "json"),
       ("content_hash", hello)]]),
  ("analysis", a [
    o [("type", s "t"), ("vendor", s "v"), ("product", s "p"), ("schema", s "s"),
       ("filename", s "f"), ("dialog", n 0), ("mediatype", s "text/plain"), ("body", s "hello"),
       ("encoding", s "none"), ("url", s "https://h/a"), ("content_hash", other)]])])

def baseStrings : Json := o (top ++ [
  ("subject", s "__REDACTED_REF_1"),
  ("redacted_from", o [("uuid", uuid), ("type", s "pii")]),
  ("parties", a [o [("name", s "__REDACTED_REF_2 and __REDACTED_REF_99999")]]),
  ("redacted_strings", a [
    o [("ref", n 1), ("type", s "FIN_ID_NUM"), ("orig", s "o")],
    o [("ref", n 99999)]])])

def baseChannels : Json := o (top ++ [
  ("parties", a [o [], o []]),
  ("sessions", a [o [("dialog", a [n 0, n 1])]]),
  ("dialog", a [
    o [("type", s "recording"), ("parties", a [n 0, n 1])],
    o [("type", s "recording"), ("parties", n 0)]]),
  ("events", a [
    o [("type", s "channel-contributors"), ("time", date), ("dialog", n 0), ("channel", n 1)],
    o [("type", s "channel-contributors"), ("time", date), ("dialog", n 1), ("channel", n 0),
       ("contributors", .null)]])])

def bases : List Json :=
  [baseSessions, baseEvents, baseTransfer, baseAnalysis, baseRedacted, baseAmended, baseParty,
   baseInlineText, baseInlineRecording, baseExternal, baseStrings, baseChannels]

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
   "message_id", "redacted_segments", "disposition", "vendor", "attachment", "x_unknown",
   "start", "duration", "session_id", "redacted_strings"]

def setAt {α : Type} (xs : List α) (i : Nat) (x : α) : List α := xs.set i x

/-- Every value one edit away from `j`, where a value is replaced with each
of `aliens` and a member is added under each of `names`. `depth` counts the
objects above `j`; members are added to the top-level object and to the
Objects of its arrays only. -/
partial def editsWith (aliens : List Json) (names : List String) (depth : Nat) (j : Json) :
    List Json :=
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
      | some (k, v) =>
        (editsWith aliens names (depth + 1) v).map fun v' => Json.obj (setAt kvs i (k, v'))
      | none => []
    let added :=
      if depth ≤ 1 then
        (names.filter fun k => (lookup k kvs).isNone).map fun k =>
          Json.obj (kvs ++ [(k, n 0)])
      else []
    removed ++ replaced ++ inner ++ added
  | .arr xs =>
    let idx := List.range xs.length
    let inner := idx.flatMap fun i =>
      match xs[i]? with
      | some x => (editsWith aliens names depth x).map fun x' => Json.arr (setAt xs i x')
      | none => []
    let shorter := if xs.isEmpty then [] else [Json.arr xs.dropLast]
    inner ++ shorter ++ [Json.arr (xs ++ [n 7]), Json.arr (xs ++ [o []])]
  | _ => []

/-- Every value one edit away from `j`, with `aliens` and `extraNames`. -/
def edits (depth : Nat) (j : Json) : List Json := editsWith aliens extraNames depth j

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
  ("extensions", a [s "x-supported"]),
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

/-! ## Syntax, content and redaction -/

/-- A vCon of one empty party and the members `extra`. -/
def within (extra : List (String × Json)) : Json := o (top ++ [("parties", a [o []])] ++ extra)

/-- A vCon whose one Analysis Object has the members `extra`. -/
def content (extra : List (String × Json)) : Json :=
  within [("analysis", a [o (("vendor", s "v") :: extra)])]

/-- An `extensions` member of the names `exts`, or none when there are none. -/
def listed (exts : List String) : List (String × Json) :=
  if exts.isEmpty then [] else [("extensions", a (exts.map s))]

/-- A vCon whose one Dialog Object has the members `members`. -/
def dialogOf (exts : List String) (members : List (String × Json)) : Json :=
  within (listed exts ++ [("sessions", a [o [("dialog", a [n 0])]]), ("dialog", a [o members])])

/-- A vCon whose one recording has the members `extra`. -/
def recording (exts : List String) (extra : List (String × Json)) : Json :=
  dialogOf exts (("type", s "recording") :: extra)

/-- §2.2 Date: RFC 3339 `date-time`, with the lower case `t` and `z`, a
fraction, offsets at their bounds, the last day of February, the leap second
at and away from the end of a month in UTC, and what the grammar refuses. -/
def dateTexts : List String :=
  ["2026-10-23T00:00:00Z", "2026-10-23t00:00:00z", "2026-10-23T23:59:59.123456789+05:30",
   "2026-10-23T00:00:00.5-23:59", "2024-02-29T12:00:00+00:00", "2000-02-29T12:00:00Z",
   "0000-01-01T00:00:00Z", "9999-12-31T23:59:59Z", "2026-12-31T23:59:60Z",
   "2026-06-30T23:59:60.5Z", "2026-12-31T18:59:60-05:00", "2027-01-01T04:59:60+05:00",
   "2026-12-30T23:59:60Z", "2026-12-31T23:58:60Z", "2026-12-31T23:59:61Z",
   "2026-02-29T12:00:00Z", "1900-02-29T12:00:00Z", "2026-04-31T12:00:00Z",
   "2026-13-01T12:00:00Z", "2026-00-10T12:00:00Z", "2026-10-00T12:00:00Z",
   "2026-10-23T24:00:00Z", "2026-10-23T12:60:00Z", "2026-10-23T12:00:00+24:00",
   "2026-10-23T12:00:00+05:60", "2026-10-23T12:00:00+0530", "2026-10-23T12:00:00+05",
   "2026-10-23T12:00:00", "2026-10-23T12:00:00.Z", "2026-10-23T12:00Z", "2026-10-23 12:00:00Z",
   "2026-10-23", "20261023T120000Z", "26-10-23T12:00:00Z", "2026-10-23T12:00:00ZZ",
   " 2026-10-23T12:00:00Z", "2026-10-23T12:00:00Z ", "2026-1o-23T12:00:00Z", ""]

def dateVectors : List Json :=
  dateTexts.map fun d =>
    o [("vcon", s "0.5.0"), ("uuid", uuid), ("created_at", s d), ("parties", a [])]

/-- §4.1.2: the text form of a UUID and what is not one. -/
def uuidTexts : List String :=
  ["018E3F72-C3A8-8B8E-B468-6DBB19D3E9D1", "00000000-0000-0000-0000-000000000000",
   "018e3f72c3a88b8eb4686dbb19d3e9d1", "018e3f72-c3a8-8b8e-b468-6dbb19d3e9dg",
   "018e3f72-c3a8-8b8e-b468-6dbb19d3e9d", "018e3f72-c3a8-8b8e-b4686-dbb19d3e9d1",
   "018e3f72-c3a8-8b8e-b468-6dbb19d3e9d1x", "{018e3f72-c3a8-8b8e-b468-6dbb19d3e9d1}",
   "urn:uuid:018e3f72-c3a8-8b8e-b468-6dbb19d3e9d1", "018e3f72_c3a8_8b8e_b468_6dbb19d3e9d1",
   "018e3f72-c3a8-8b8e-b468-6dbb19d3e9+1", ""]

def uuidVectors : List Json :=
  uuidTexts.map fun u =>
    o [("vcon", s "0.5.0"), ("uuid", s u), ("created_at", date), ("parties", a [])]

/-- §2.2 Mediatype. -/
def mediatypeTexts : List String :=
  ["text/plain", "TEXT/PLAIN", "text/plain; charset=utf-8", "text/plain ;x", "text/plain;",
   "application/vnd.api+json", "audio/x-wav", "text", "text/", "/plain", "text/pl ain",
   "text/plain/x", "te(xt/plain", "text/pl@in", " text/plain", "text /plain", ""]

def mediatypeVectors : List Json := mediatypeTexts.map fun m => content [("mediatype", s m)]

/-- §2.2 ContentHash and §2.4.2 `content_hash`, beside a `url`. -/
def hashValues : List Json :=
  [hello, s "sha512-eA", s "sha512-", s "sha512", s "SHA512-eA", s "sha-512-eA", s "sha512-e",
   s "sha512-eAeAe", s "sha512-e=", s "sha512-eA==", s "md5-eA", s "-eA", s "sha512-e+",
   s "sha512-e/", a [], a [hello], a [hello, s "md5-eA"], a [hello, n 1], a [s "sha512"]]

def hashVectors : List Json :=
  hashValues.map fun h => content [("url", s "https://h/a"), ("content_hash", h)]

/-- §2.4.1: an HTTPS URL. -/
def urlTexts : List String :=
  ["https://h", "HTTPS://h/v", "hTtPs://h", "https://h?x#y", "http://h/v", "https://",
   "https:///v", "https://?x", "https://#x", "https:/h", "https:h", "ftp://h", " https://h",
   "h", ""]

def urlVectors : List Json :=
  (urlTexts.map fun u => content [("url", s u), ("content_hash", hello)]) ++
  (urlTexts.map fun u =>
    o (top ++ [("amended_from", o [("url", s u), ("content_hash", hello)]), ("parties", a [])]))

/-- §4.4.6: a DID. -/
def didTexts : List String :=
  ["did:example:123", "did:web:example.com:user", "did:example:a%4fb", "did:example:a%4F",
   "did:e1:a.b-c_d", "did:example:a%4", "did:example:a%", "did:example:a%zz", "did:example:",
   "did:example:a:", "did:Example:a", "did::a", "DID:example:a", "did:example:a#k",
   "did:example:a/b", "did:example:a?x", "did:example", "did:", "example", ""]

def didVectors : List Json := didTexts.map fun d => o (top ++ [("parties", a [o [("did", s d)]])])

/-- §4.4.9: a Civicaddress Object. -/
def civicVectors : List Json :=
  [o [], o [("country", s "US"), ("pc", s "1")], o [("x", s "y")], o [("Country", s "US")],
   o [("A1", s "x")], o [("country", n 1)], o [("country", .null)]].map fun c =>
    o (top ++ [("parties", a [o [("civicaddress", c)]])])

/-- §2.3, §2.4.2: an inline file as `body`, `encoding` and `content_hash`
members; `none` where the member is absent. -/
def inlineCases : List (Option Json × Option Json × Option Json) :=
  [(some (s "hello"), some (s "none"), some hello),
   (some (s "hello"), some (s "none"), some other),
   (some (s "hello"), some (s "none"), some (a [hello, other])),
   (some (s "hello"), some (s "none"), some (a [hello, s "md5-eA"])),
   (some (s "hello"), some (s "none"), none),
   (some (s "héllo ✓"), some (s "none"), some (s (sha512Token "héllo ✓".toUTF8.toList))),
   (some (s "héllo ✓"), some (s "none"), some hello),
   (some (s ""), some (s "none"), some hello),
   (some (s ""), none, some hello),
   (some (s ""), none, none),
   (some .null, none, some hello),
   (some .null, none, none),
   (some (s "hello"), none, none),
   (some (s "hello"), some (n 1), none),
   (some (s "hello"), some .null, none),
   (some (n 1), some (s "none"), none),
   (some (o []), some (s "none"), none),
   (some (s "aGVsbG8"), some (s "base64url"), some hello),
   (some (s "aGVsbG8"), some (s "base64url"), some other),
   (some (s "aGVsbG9"), some (s "base64url"), some hello),
   (some (s "aGVsbG8="), some (s "base64url"), none),
   (some (s "aGVs+G8"), some (s "base64url"), none),
   (some (s "aGVsb"), some (s "base64url"), none),
   (some (s "aGVsbA"), some (s "base64url"), none),
   (some (s "aGVsbB"), some (s "base64url"), some hello),
   (some (n 1), some (s "base64url"), none),
   (some (o [("k", n 1)]), some (s "json"), some other),
   (some (s "hello"), some (s "json"), some other),
   (some (a []), some (s "json"), none),
   (some (s "hello"), some (s "x-enc"), some other),
   (none, some (s "none"), none),
   (none, none, some hello)]

def member (k : String) (x : Option Json) : List (String × Json) :=
  match x with
  | some j => [(k, j)]
  | none => []

def inlineVectors : List Json :=
  inlineCases.map fun (b, e, h) =>
    content ([("mediatype", s "text/plain")] ++ member "body" b ++ member "encoding" e ++
      member "content_hash" h)

/-- §4.5.9: the `parties` and the `session_id` of one Dialog Object. -/
def sessionIdCases : List (Option Json × Json) :=
  [(some (n 0), o []), (some (n 0), o [("local", s "l")]), (some (n 0), o [("remote", s "r")]),
   (some (n 0), o [("local", n 1)]), (some (n 0), o [("remote", .null)]), (some (n 0), a [o []]),
   (some (n 0), s "x"), (none, o []), (none, a []), (none, a [o []]), (some (a []), a []),
   (some (a [n 0]), a [o []]), (some (a [n 0]), a [o [], o []]), (some (a [n 0, n 0]), a [o []]),
   (some (a [.null]), a [o []]), (some (a [n 0]), a [a [o []]]), (some (a [a [n 0]]), a [o []]),
   (some (a [a [n 0, n 0]]), a [a [o [], o []]]), (some (a [a [n 0, n 0]]), a [a [o []]]),
   (some (a [a [n 0]]), a [a [o [("local", n 1)]]]), (some (a [n 0, a [n 0]]), a [o [], a [o []]]),
   (some (a [n 0]), a [n 1])]

def sessionIdVectors : List Json :=
  sessionIdCases.map fun (ps, sid) => recording [] (member "parties" ps ++ [("session_id", sid)])

/-- §4.1.16, §4.8.1: values of `redacted_strings`. -/
def redactedValues : List Json :=
  [a [], a [o [("ref", n 1)], o [("ref", n 1)]], a [o [("ref", n 1)], o [("ref", n 2)]],
   a [o [("ref", n 0)]], a [o [("ref", n 99999)]], a [o [("ref", n 100000)]],
   a [o [("ref", s "1")]], a [o [("type", s "t")]], a [o [("ref", n 2), ("orig", n 1)]],
   a [o [("ref", n 2), ("type", .null)]], a [n 1], o []]

def redactedVectors : List Json := redactedValues.map fun r => within [("redacted_strings", r)]

/-- §4.1.3: a value of an extension, with and without an entry in
`extensions`. -/
def extensionValueVectors : List Json :=
  ([[], ["x-supported"]] : List (List String)).flatMap fun exts =>
    [dialogOf exts [("type", s "x-kind")],
     recording exts [("disposition", s "x-d")],
     recording exts [("body", s "hello"), ("encoding", s "x-enc"), ("mediatype", s "text/plain")],
     within (listed exts ++
       [("sessions", a [o [("sessions", a [o [("session", n 0), ("type", s "x-rel")]])]])]),
     within (listed exts ++ [("events", a [o [("type", s "x-custom"), ("time", date)]])])]

def syntaxVectors : List Json :=
  dateVectors ++ uuidVectors ++ mediatypeVectors ++ hashVectors ++ urlVectors ++ didVectors ++
  civicVectors ++ inlineVectors ++ sessionIdVectors ++ redactedVectors ++ extensionValueVectors

/-- Every vector, in the order written. -/
def vectors : List Json :=
  markerVectors ++ extensionVectors ++ eventVectors ++ mutationVectors ++ syntaxVectors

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
      let broken := violationsAll supported v
      ("unsigned", if validAll supported v then "valid" else "invalid", broken)
  o [("id", n id), ("form", s form), ("verdict", s verdict),
     ("rule", match broken.head? with | some r => s r | none => .null),
     ("rules", strs broken), ("vcon", v)]

/-- The first line of the vector file. -/
def header : Json :=
  o [("draft", s "draft-ietf-vcon-vcon-core-05"), ("supported", strs supported),
     ("vectors", n vectors.length), ("rules", strs (allRules.map (·.id)))]

end VconCore05.Gen
