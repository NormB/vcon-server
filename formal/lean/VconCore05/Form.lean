/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.Json

/-!
# The form of a vCon (draft-ietf-vcon-vcon-core-05 §3, §6.4)

§3 gives three forms: unsigned, signed and encrypted. §6.4 tells them apart
by the members present.

Stricter reading. §6.4 calls its rules "the recommended
approaches" and does not say what a body is that carries the markers of two
forms, or of none. The model takes the reading that refuses most: a body is
in a form only when the markers of exactly that form are present. A body
with the markers of two forms is `ambiguous`; a body with no marker is
`none`, even when it has a `uuid` (the unsigned markers are the
six of §6.4 and no other).
-/

namespace VconCore05

/-- The three forms of §3. -/
inductive Form where
  | unsigned
  | signed
  | encrypted
  deriving DecidableEq, Repr

/-- What §6.4 says of a body: one form, no form, or the markers of more than
one. -/
inductive Class where
  | one (f : Form)
  | none
  | ambiguous
  deriving DecidableEq, Repr

/-- §6.4: "The presence of one or more of the following parameters indicates
that the vCon is in the unsigned form". -/
def unsignedMarkers : List String :=
  ["parties", "dialog", "analysis", "attachments", "sessions", "events"]

/-- Whether `v` carries the markers of form `f` (§6.4): one of the six for
unsigned, both `payload` and `signatures` for signed, both `ciphertext` and
`recipients` for encrypted. -/
def marked (f : Form) (v : Json) : Bool :=
  match f with
  | .unsigned => unsignedMarkers.any v.has
  | .signed => v.has "payload" && v.has "signatures"
  | .encrypted => v.has "ciphertext" && v.has "recipients"

/-- The form classifier. It is a total function, so it never answers twice. -/
def classify (v : Json) : Class :=
  match marked .unsigned v, marked .signed v, marked .encrypted v with
  | true, false, false => .one .unsigned
  | false, true, false => .one .signed
  | false, false, true => .one .encrypted
  | false, false, false => .none
  | _, _, _ => .ambiguous

theorem forall_form {P : Form → Prop} :
    (∀ g, P g) ↔ P .unsigned ∧ P .signed ∧ P .encrypted :=
  ⟨fun h => ⟨h _, h _, h _⟩, fun ⟨a, b, c⟩ g => by cases g <;> assumption⟩

theorem exists_form {P : Form → Prop} :
    (∃ g, P g) ↔ P .unsigned ∨ P .signed ∨ P .encrypted :=
  ⟨fun ⟨g, h⟩ => by cases g <;> simp [h],
   fun h => by
    rcases h with h | h | h
    · exact ⟨_, h⟩
    · exact ⟨_, h⟩
    · exact ⟨_, h⟩⟩

/-- The classifier answers `one f` exactly when the markers of `f` are
present and those of the two other forms are not. -/
theorem classify_one_iff (v : Json) (f : Form) :
    classify v = .one f ↔ marked f v = true ∧ ∀ g, g ≠ f → marked g v = false := by
  unfold classify
  rw [forall_form]
  cases f <;>
    (generalize marked .unsigned v = u
     generalize marked .signed v = s
     generalize marked .encrypted v = e
     cases u <;> cases s <;> cases e <;> simp)

/-- The classifier never returns two forms. -/
theorem classify_unique {v : Json} {f g : Form}
    (hf : classify v = .one f) (hg : classify v = .one g) : f = g := by
  rw [hf] at hg
  cases hg
  rfl

/-- A classified body carries the markers of one form only. -/
theorem classify_one_exclusive {v : Json} {f g : Form}
    (hf : classify v = .one f) (hg : marked g v = true) : g = f := by
  have h := ((classify_one_iff v f).mp hf).2 g
  cases hd : decide (g = f) with
  | true => exact of_decide_eq_true hd
  | false =>
    have := h (of_decide_eq_false hd)
    rw [this] at hg
    cases hg

/-- No form: no marker of any form. -/
theorem classify_none_iff (v : Json) :
    classify v = .none ↔ ∀ f, marked f v = false := by
  unfold classify
  rw [forall_form]
  generalize marked .unsigned v = u
  generalize marked .signed v = s
  generalize marked .encrypted v = e
  cases u <;> cases s <;> cases e <;> simp

/-- Ambiguous: the markers of two different forms. -/
theorem classify_ambiguous_iff (v : Json) :
    classify v = .ambiguous ↔ ∃ f g, f ≠ g ∧ marked f v = true ∧ marked g v = true := by
  unfold classify
  simp only [exists_form]
  generalize marked .unsigned v = u
  generalize marked .signed v = s
  generalize marked .encrypted v = e
  cases u <;> cases s <;> cases e <;> simp

/-- The classifier is total: every body is in one form, in none, or
ambiguous, and these three exclude each other because `classify` is a
function. -/
theorem classify_total (v : Json) :
    (∃ f, classify v = .one f) ∨ classify v = .none ∨ classify v = .ambiguous := by
  cases h : classify v with
  | one f => exact .inl ⟨f, rfl⟩
  | none => exact .inr (.inl rfl)
  | ambiguous => exact .inr (.inr rfl)

end VconCore05
