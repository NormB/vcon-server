/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/

/-!
# An abstract JSON value

The model reads a vCon as a JSON value and nothing more. Strings are opaque:
the syntax of a Date (§2.2), of a uuid (§4.1.2) or of a media type is not
modelled, only "is a String". Numbers are integers; an UnsignedInt (§2.2) is
a non-negative one. Fractions (UnsignedFloat) are not modelled.

An object is a list of members in the order written. A lookup returns the
first member of that name; the generator never writes a name twice.
-/

namespace VconCore05

/-- A JSON value. -/
inductive Json where
  | null
  | bool (b : Bool)
  | num (n : Int)
  | str (s : String)
  | arr (xs : List Json)
  | obj (kvs : List (String × Json))
  deriving Inhabited

/-- The first value under `k` in a member list. -/
def lookup (k : String) : List (String × Json) → Option Json
  | [] => none
  | (k', v) :: r => if k' = k then some v else lookup k r

/-- The member list without any member named `k`. -/
def eraseKey (k : String) : List (String × Json) → List (String × Json)
  | [] => []
  | (k', v) :: r => if k' = k then eraseKey k r else (k', v) :: eraseKey k r

namespace Json

/-- The members of an object; a value that is not an object has none. -/
def members : Json → List (String × Json)
  | .obj kvs => kvs
  | _ => []

/-- The member `k` of an object. -/
def get? (j : Json) (k : String) : Option Json := lookup k j.members

/-- Whether an object has a member `k`. -/
def has (j : Json) (k : String) : Bool := (j.get? k).isSome

/-- `j` with the member `k` set to `v`, as the first member. Any other
member named `k` is dropped, so that the name stays unique. -/
def set (j : Json) (k : String) (v : Json) : Json := .obj ((k, v) :: eraseKey k j.members)

/-- `j` without the member `k`. -/
def erase (j : Json) (k : String) : Json := .obj (eraseKey k j.members)

/-- `j` without the members named in `ks`. -/
def eraseAll (j : Json) (ks : List String) : Json :=
  .obj (j.members.filter fun p => !ks.contains p.1)

def isObj : Json → Bool
  | .obj _ => true
  | _ => false

def isStr : Json → Bool
  | .str _ => true
  | _ => false

/-- An UnsignedInt (§2.2): a non-negative integer. -/
def asNat? : Json → Option Nat
  | .num (.ofNat n) => some n
  | _ => none

/-- Whether the member `k` is absent or a String. -/
def strOrAbsent (j : Json) (k : String) : Bool :=
  match j.get? k with
  | none => true
  | some v => v.isStr

/-- Whether the member `k` is present and a String. -/
def hasStr (j : Json) (k : String) : Bool :=
  match j.get? k with
  | some (.str _) => true
  | _ => false

/-- Whether the member `k` is the String `s`. -/
def strIs (j : Json) (k s : String) : Bool :=
  match j.get? k with
  | some (.str t) => t == s
  | _ => false

/-- The elements of the array member `k`; none when `k` is absent or is not
an array. -/
def items (j : Json) (k : String) : List Json :=
  match j.get? k with
  | some (.arr xs) => xs
  | _ => []

/-- Whether the member `k` is absent or an array of objects. -/
def objArrOrAbsent (j : Json) (k : String) : Bool :=
  match j.get? k with
  | none => true
  | some (.arr xs) => xs.all isObj
  | some _ => false

/-- The strings of a `String[]`, or `none` when the value is not one. -/
def strList? : Json → Option (List String)
  | .arr xs => xs.mapM fun | .str s => some s | _ => none
  | _ => none

/-- Whether the member `k` is absent or a `String[]`. -/
def strArrOrAbsent (j : Json) (k : String) : Bool :=
  match j.get? k with
  | none => true
  | some v => v.strList?.isSome

/-- The names in the `String[]` member `k`; none when it is absent or is not
a `String[]`. -/
def names (j : Json) (k : String) : List String :=
  match j.get? k with
  | some v => v.strList?.getD []
  | none => []

end Json

/-! ## Index values -/

/-- The shapes an index member may take. -/
inductive Shape where
  /-- `UnsignedInt` -/
  | one
  /-- `UnsignedInt[]` -/
  | many
  /-- `UnsignedInt | UnsignedInt[]` -/
  | either
  /-- `UnsignedInt | UnsignedInt[] | (UnsignedInt | UnsignedInt[] | null)[]`,
  the Dialog Object `parties` (§4.5.4) -/
  | channels
  /-- `UnsignedInt | UnsignedInt[] | null`, the Event Object `contributors`
  (§4.3.7) -/
  | nullable

/-- The indices of an `UnsignedInt[]`. -/
def natList? (xs : List Json) : Option (List Nat) := xs.mapM Json.asNat?

/-- The indices of one channel of a Dialog Object `parties`: an index, an
array of indices, or null for a channel with no party. -/
def channel? : Json → Option (List Nat)
  | .null => some []
  | .num (.ofNat n) => some [n]
  | .arr xs => natList? xs
  | _ => none

/-- Every index a value of shape `sh` holds, or `none` when the value does
not have that shape. -/
def idx? (sh : Shape) (j : Json) : Option (List Nat) :=
  match sh, j with
  | .one, .num (.ofNat n) => some [n]
  | .many, .arr xs => natList? xs
  | .either, .num (.ofNat n) => some [n]
  | .either, .arr xs => natList? xs
  | .channels, .num (.ofNat n) => some [n]
  | .channels, .arr xs => (xs.mapM channel?).map List.flatten
  | .nullable, .null => some []
  | .nullable, .num (.ofNat n) => some [n]
  | .nullable, .arr xs => natList? xs
  | _, _ => none

/-- The indices under the member `k` of `o`, read with shape `sh`; none when
`k` is absent or does not have that shape. -/
def refs (sh : Shape) (o : Json) (k : String) : List Nat :=
  match o.get? k with
  | some j => (idx? sh j).getD []
  | none => []

/-- Whether the member `k` of `o` is absent, or has shape `sh` with every
index below `n`. This is the one definition of "no dangling reference". -/
def refOk (sh : Shape) (n : Nat) (o : Json) (k : String) : Bool :=
  match o.get? k with
  | none => true
  | some j =>
    match idx? sh j with
    | none => false
    | some is => is.all (· < n)

/-! ## Lookups after an edit -/

@[simp] theorem lookup_eraseKey_self (k : String) (kvs : List (String × Json)) :
    lookup k (eraseKey k kvs) = none := by
  induction kvs with
  | nil => rfl
  | cons p r ih =>
    obtain ⟨k', v⟩ := p
    by_cases h : k' = k <;> simp [eraseKey, lookup, h, ih]

theorem lookup_eraseKey_ne {k k' : String} (h : k' ≠ k) (kvs : List (String × Json)) :
    lookup k (eraseKey k' kvs) = lookup k kvs := by
  induction kvs with
  | nil => rfl
  | cons p r ih =>
    obtain ⟨k'', v⟩ := p
    by_cases h1 : k'' = k'
    · have : k'' ≠ k := by rw [h1]; exact h
      simp [eraseKey, lookup, h1, ih, h]
    · by_cases h2 : k'' = k
      · subst h2; simp [eraseKey, lookup, h1]
      · simp [eraseKey, lookup, h1, h2, ih]

theorem lookup_filter (P : String → Bool) (k : String) (kvs : List (String × Json)) :
    lookup k (kvs.filter fun p => P p.1) = if P k then lookup k kvs else none := by
  induction kvs with
  | nil => simp [lookup]
  | cons p r ih =>
    obtain ⟨k', v⟩ := p
    by_cases h1 : k' = k
    · subst h1
      cases hp : P k' <;> simp [List.filter, hp, lookup, ih]
    · cases hp : P k' <;> simp [List.filter, hp, lookup, h1, ih]

namespace Json

@[simp] theorem members_obj (kvs : List (String × Json)) : (Json.obj kvs).members = kvs := rfl

@[simp] theorem get?_set_self (j : Json) (k : String) (v : Json) :
    (j.set k v).get? k = some v := by
  simp [set, get?, lookup]

theorem get?_set_ne {k k' : String} (h : k' ≠ k) (j : Json) (v : Json) :
    (j.set k' v).get? k = j.get? k := by
  simp [set, get?, lookup, h, lookup_eraseKey_ne h]

@[simp] theorem get?_erase_self (j : Json) (k : String) : (j.erase k).get? k = none := by
  simp [erase, get?]

theorem get?_erase_ne {k k' : String} (h : k' ≠ k) (j : Json) :
    (j.erase k').get? k = j.get? k := by
  simp [erase, get?, lookup_eraseKey_ne h]

theorem get?_eraseAll_of_mem {k : String} {ks : List String} (h : k ∈ ks) (j : Json) :
    (j.eraseAll ks).get? k = none := by
  have := lookup_filter (fun s => !ks.contains s) k j.members
  simpa [eraseAll, get?, h] using this

theorem get?_eraseAll_of_not_mem {k : String} {ks : List String} (h : k ∉ ks) (j : Json) :
    (j.eraseAll ks).get? k = j.get? k := by
  have := lookup_filter (fun s => !ks.contains s) k j.members
  simpa [eraseAll, get?, h] using this

end Json

end VconCore05
