/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/

/-!
# The syntax of the Strings a vCon holds, and its hash

draft-ietf-vcon-vcon-core-05 §2.2 gives some Strings a form: a Date, a
Mediatype and a ContentHash; §4.1.2 names a UUID, §2.4.1 an HTTPS URL, §4.4.6
a DID URI, and §2.3 the Base64url text of an inline file. Each is a function
from the characters of a String to true or false, written from the grammar
the draft cites. §2.4.2 names SHA-512 for a ContentHash; `sha512` is that
function, from FIPS 180-4, on bytes.

Nothing here is proved. The functions are total by structural recursion or
bounded loops, and the oracle runs them.
-/

namespace VconCore05

/-! ## Characters -/

def isHex (c : Char) : Bool :=
  c.isDigit || (97 ≤ c.toNat && c.toNat ≤ 102) || (65 ≤ c.toNat && c.toNat ≤ 70)

/-- The number two decimal digits write. -/
def num2 (a b : Char) : Option Nat :=
  if a.isDigit && b.isDigit then some ((a.toNat - 48) * 10 + (b.toNat - 48)) else none

/-! ## Date (§2.2): "the form of an [RFC3339] date string" -/

/-- RFC 3339 §5.7: the days of a month, 29 in February of a leap year
(Appendix C). -/
def daysIn (y m : Nat) : Nat :=
  if m == 2 then (if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 then 29 else 28)
  else if m == 4 || m == 6 || m == 9 || m == 11 then 30
  else 31

/-- RFC 3339 §5.6 `time-offset`: `Z`, or a sign, an hour from 00 to 23, a
colon and a minute from 00 to 59. The note of §5.6 lets `z` stand for `Z`.
The value is the offset in minutes east of UTC. -/
def offset? : List Char → Option Int
  | [z] => if z == 'Z' || z == 'z' then some 0 else none
  | [sg, h1, h2, ':', m1, m2] =>
    match num2 h1 h2, num2 m1 m2 with
    | some h, some m =>
      if h ≤ 23 && m ≤ 59 then
        if sg == '+' then some (Int.ofNat (h * 60 + m))
        else if sg == '-' then some (- Int.ofNat (h * 60 + m))
        else none
      else none
    | _, _ => none
  | _ => none

/-- What follows the seconds: `time-secfrac` (a point and one digit or
more), if any, then the offset. -/
def fracOffset? : List Char → Option Int
  | '.' :: r =>
    if (r.takeWhile Char.isDigit).isEmpty then none else offset? (r.dropWhile Char.isDigit)
  | r => offset? r

/-- RFC 3339 §5.7: a second of 60 is a leap second, "at the end of a month"
in UTC: the time in UTC is 23:59 and the day in UTC is the last of its month.
`d` is the local day of month `mo` of year `y`, `mins` the local minute of
the day, `off` the offset. -/
def leapPlace (y mo d mins : Nat) (off : Int) : Bool :=
  let utc : Int := Int.ofNat mins - off
  if utc < 0 then utc + 1440 == 1439 && d == 1
  else if utc ≥ 1440 then utc - 1440 == 1439 && d + 1 == daysIn y mo
  else utc == 1439 && d == daysIn y mo

/-- RFC 3339 §5.6 `date-time`: `full-date "T" full-time`, with the
restrictions of §5.7 on the month, the day, the hour, the minute and the
second. The note of §5.6 lets `t` stand for `T`.
**Stricter reading**: the same note lets an application write a space for
the `T`; the grammar does not, and the model follows the grammar. -/
def isDate (s : String) : Bool :=
  match s.toList with
  | y1 :: y2 :: y3 :: y4 :: '-' :: mo1 :: mo2 :: '-' :: d1 :: d2 :: t ::
      h1 :: h2 :: ':' :: mi1 :: mi2 :: ':' :: s1 :: s2 :: rest =>
    (t == 'T' || t == 't') &&
    match num2 y1 y2, num2 y3 y4, num2 mo1 mo2, num2 d1 d2, num2 h1 h2, num2 mi1 mi2,
        num2 s1 s2, fracOffset? rest with
    | some ya, some yb, some mo, some d, some h, some mi, some sec, some off =>
      let y := ya * 100 + yb
      1 ≤ mo && mo ≤ 12 && 1 ≤ d && d ≤ daysIn y mo && h ≤ 23 && mi ≤ 59 &&
        (sec ≤ 59 || (sec == 60 && leapPlace y mo d (h * 60 + mi) off))
    | _, _, _, _, _, _, _, _ => false
  | _ => false

/-! ## UUID (§4.1.2) -/

/-- RFC 9562 §4: the text form, 8-4-4-4-12 hexadecimal digits in either
case. -/
def isUuid (s : String) : Bool :=
  let cs := s.toList
  cs.length == 36 && (List.range 36).all fun i =>
    match cs[i]? with
    | some c => if i == 8 || i == 13 || i == 18 || i == 23 then c == '-' else isHex c
    | none => false

/-! ## Mediatype (§2.2): `type "/" subtype` "as defined in section 5.1 of
[MIME]" -/

/-- RFC 2045 §5.1 `token`: US-ASCII but the space, the controls and the
tspecials. -/
def isTokenChar (c : Char) : Bool :=
  33 ≤ c.toNat && c.toNat ≤ 126 && !"()<>@,;:\\\"/[]?=".toList.contains c

def isToken (cs : List Char) : Bool := !cs.isEmpty && cs.all isTokenChar

def trimEnd (cs : List Char) : List Char :=
  (cs.reverse.dropWhile fun c => c == ' ' || c == '\t').reverse

/-- A type, a slash and a subtype, each a token. What follows a `;` is the
parameters of RFC 2045 §5.1, which §4.5.5 expects ("multi-part will also
likely include the boundary parameter"); they are not read. -/
def isMediatype (s : String) : Bool :=
  let essence := trimEnd (s.toList.takeWhile (· != ';'))
  match essence.dropWhile (· != '/') with
  | '/' :: sub => isToken (essence.takeWhile (· != '/')) && isToken sub
  | _ => false

/-! ## Base64url (§2.3, §2.2 ContentHash): "see Section 2 [JWS]", without
padding -/

def isB64Char (c : Char) : Bool := c.isAlphanum || c == '-' || c == '_'

/-- Text of the base64url alphabet whose length an encoding can have: four
characters for three bytes, so never one character over a multiple of four. -/
def isBase64url (cs : List Char) : Bool := cs.length % 4 != 1 && cs.all isB64Char

def b64Val (c : Char) : Option Nat :=
  if c.isUpper then some (c.toNat - 65)
  else if c.isLower then some (c.toNat - 97 + 26)
  else if c.isDigit then some (c.toNat - 48 + 52)
  else if c == '-' then some 62
  else if c == '_' then some 63
  else none

/-- The bytes base64url text encodes; none when it encodes none: a character
outside the alphabet, a length no encoding has, or bits after the last whole
byte that are not zero (RFC 4648 §3.5). -/
def b64Decode : List Char → Option (List UInt8)
  | [] => some []
  | [a, b] =>
    match b64Val a, b64Val b with
    | some x, some y => if y % 16 != 0 then none else some [UInt8.ofNat (x * 4 + y / 16)]
    | _, _ => none
  | [a, b, c] =>
    match b64Val a, b64Val b, b64Val c with
    | some x, some y, some z =>
      if z % 4 != 0 then none
      else some [UInt8.ofNat (x * 4 + y / 16), UInt8.ofNat (y % 16 * 16 + z / 4)]
    | _, _, _ => none
  | a :: b :: c :: d :: r =>
    match b64Val a, b64Val b, b64Val c, b64Val d, b64Decode r with
    | some x, some y, some z, some w, some rest =>
      some (UInt8.ofNat (x * 4 + y / 16) :: UInt8.ofNat (y % 16 * 16 + z / 4) ::
        UInt8.ofNat (z % 4 * 64 + w) :: rest)
    | _, _, _, _, _ => none
  | _ => none

def b64Char (n : Nat) : Char :=
  if n < 26 then Char.ofNat (65 + n)
  else if n < 52 then Char.ofNat (97 + (n - 26))
  else if n < 62 then Char.ofNat (48 + (n - 52))
  else if n == 62 then '-'
  else '_'

/-- Bytes as base64url text without padding. -/
def b64Encode : List UInt8 → List Char
  | [] => []
  | [a] => [b64Char (a.toNat / 4), b64Char (a.toNat % 4 * 16)]
  | [a, b] =>
    [b64Char (a.toNat / 4), b64Char (a.toNat % 4 * 16 + b.toNat / 16), b64Char (b.toNat % 16 * 4)]
  | a :: b :: c :: r =>
    b64Char (a.toNat / 4) :: b64Char (a.toNat % 4 * 16 + b.toNat / 16) ::
      b64Char (b.toNat % 16 * 4 + c.toNat / 64) :: b64Char (c.toNat % 64) :: b64Encode r

/-! ## ContentHash (§2.2) -/

/-- The algorithm and the digest of a ContentHash token: "Hash algorithm
identifiers MUST use only lowercase letters, and they MUST NOT contain hyphen
characters. The character following the algorithm string MUST be a hyphen";
then "the Base64Url encoded ... digest". The identifier the draft itself
names, `sha512`, has digits, so digits are taken with the lowercase letters. -/
def hashParts? (s : String) : Option (List Char × List Char) :=
  let cs := s.toList
  match cs.dropWhile (· != '-') with
  | '-' :: digest => some (cs.takeWhile (· != '-'), digest)
  | _ => none

def isHashToken (s : String) : Bool :=
  match hashParts? s with
  | some (alg, digest) =>
    !alg.isEmpty && alg.all (fun c => c.isLower || c.isDigit) && !digest.isEmpty &&
      isBase64url digest
  | none => false

/-! ## HTTPS URL (§2.4.1): "HTTPS MUST be used for retrieval" -/

/-- The scheme `https`, in either case (RFC 3986 §3.1), `://` and a host
that is not empty. The rest of the URL is not read. -/
def isHttps (s : String) : Bool :=
  let cs := s.toList
  (cs.take 8).map Char.toLower == "https://".toList &&
    !((cs.drop 8).takeWhile fun c => c != '/' && c != '?' && c != '#').isEmpty

/-! ## DID (§4.4.6): "MUST be a valid DID URI" -/

/-- The characters of a `method-specific-id` (DID Core §3.1): `idchar`, the
colons between them, and percent-encoded octets. -/
def isDidId : List Char → Bool
  | [] => true
  | '%' :: a :: b :: r => isHex a && isHex b && isDidId r
  | ['%'] => false
  | ['%', _] => false
  | c :: r => (c.isAlphanum || c == '.' || c == '-' || c == '_' || c == ':') && isDidId r

/-- DID Core §3.1: `did:`, a method name of lowercase letters and digits, a
colon, and a method-specific id that is not empty and does not end with a
colon.
**Stricter reading**: "DID URI" is read as a DID, not a DID URL, which adds a
path, a query or a fragment (DID Core §3.2): the member names a party. -/
def isDid (s : String) : Bool :=
  match s.toList with
  | 'd' :: 'i' :: 'd' :: ':' :: rest =>
    let method := rest.takeWhile (· != ':')
    match rest.dropWhile (· != ':') with
    | ':' :: id =>
      !method.isEmpty && method.all (fun c => c.isLower || c.isDigit) && !id.isEmpty &&
        id.getLast? != some ':' && isDidId id
    | _ => false
  | _ => false

/-! ## SHA-512 (§2.4.2: "The SHA-512 algorithm MUST be supported"), FIPS 180-4 -/

/-- FIPS 180-4 §4.2.3: the first 64 bits of the fractional parts of the cube
roots of the first 80 primes. -/
def sha512K : Array UInt64 := #[
  0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc,
  0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
  0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
  0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
  0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
  0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
  0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4,
  0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
  0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
  0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
  0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30,
  0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
  0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8,
  0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
  0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
  0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
  0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178,
  0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
  0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c,
  0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817]

/-- FIPS 180-4 §5.3.5: the initial hash value. -/
def sha512H : Array UInt64 := #[
  0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1, 0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179]

def rotr (x : UInt64) (n : UInt64) : UInt64 := (x >>> n) ||| (x <<< (64 - n))

/-- FIPS 180-4 §5.1.2: the message, a 1 bit, zeros, and the length in bits
as 128 bits, to a multiple of 1024 bits. -/
def sha512Pad (msg : List UInt8) : Array UInt8 :=
  let ml := msg.length
  let zeros := (239 - ml % 128) % 128
  let len := (List.range 16).map fun i => UInt8.ofNat (ml * 8 / 256 ^ (15 - i) % 256)
  (msg ++ [0x80] ++ List.replicate zeros 0 ++ len).toArray

/-- FIPS 180-4 §6.4: the SHA-512 digest of `msg`, 64 bytes. -/
def sha512 (msg : List UInt8) : List UInt8 := Id.run do
  let bytes := sha512Pad msg
  let mut h := sha512H
  for blk in [0 : bytes.size / 128] do
    let mut w : Array UInt64 := #[]
    for t in [0:16] do
      let mut x : UInt64 := 0
      for j in [0:8] do
        x := (x <<< 8) ||| (bytes[blk * 128 + t * 8 + j]!).toUInt64
      w := w.push x
    for t in [16:80] do
      let s0 := rotr w[t - 15]! 1 ^^^ rotr w[t - 15]! 8 ^^^ (w[t - 15]! >>> 7)
      let s1 := rotr w[t - 2]! 19 ^^^ rotr w[t - 2]! 61 ^^^ (w[t - 2]! >>> 6)
      w := w.push (w[t - 16]! + s0 + w[t - 7]! + s1)
    let mut a := h[0]!
    let mut b := h[1]!
    let mut c := h[2]!
    let mut d := h[3]!
    let mut e := h[4]!
    let mut f := h[5]!
    let mut g := h[6]!
    let mut hh := h[7]!
    for t in [0:80] do
      let t1 := hh + (rotr e 14 ^^^ rotr e 18 ^^^ rotr e 41) + ((e &&& f) ^^^ (~~~ e &&& g)) +
        sha512K[t]! + w[t]!
      let t2 := (rotr a 28 ^^^ rotr a 34 ^^^ rotr a 39) + ((a &&& b) ^^^ (a &&& c) ^^^ (b &&& c))
      hh := g
      g := f
      f := e
      e := d + t1
      d := c
      c := b
      b := a
      a := t1 + t2
    h := #[h[0]! + a, h[1]! + b, h[2]! + c, h[3]! + d, h[4]! + e, h[5]! + f, h[6]! + g,
      h[7]! + hh]
  return h.toList.flatMap fun x =>
    (List.range 8).map fun i => (x >>> UInt64.ofNat (8 * (7 - i))).toUInt8

/-- The ContentHash token of `msg` under SHA-512. -/
def sha512Token (msg : List UInt8) : String :=
  "sha512-" ++ String.ofList (b64Encode (sha512 msg))

end VconCore05
