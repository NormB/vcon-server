/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.Migrate
import VconCore05.Theorems

/-!
# The migration yields a valid 0.5.0 vCon

`migrate_valid`: for a 0.4.0 vCon that keeps `valid04` and is `migratable`,
`migrate` yields a vCon that keeps `valid05`.

`migrate_needs_transfer_start`: outside that domain it need not. The
counterexample is a 0.4.0 vCon that -04 allows and that has no valid 0.5.0
image under Appendix A.1.
-/

namespace VconCore05

/-! ## The members of the migrated top-level object -/

theorem get?_rename_other {v : Json} {old new k : String} (h1 : old ≠ k) (h2 : new ≠ k) :
    (rename v old new).get? k = v.get? k := by
  unfold rename
  cases v.get? old with
  | none => rfl
  | some x => simp only; rw [Json.get?_set_ne h2, Json.get?_erase_ne h1]

theorem get?_rename_old {v : Json} {old new : String} (h : new ≠ old) :
    (rename v old new).get? old = none := by
  unfold rename
  cases hx : v.get? old with
  | none => simpa using hx
  | some x => simp only; rw [Json.get?_set_ne h, Json.get?_erase_self]

theorem get?_rename_new {v : Json} {old new : String} (h : v.get? new = none) :
    (rename v old new).get? new = v.get? old := by
  unfold rename
  cases hx : v.get? old with
  | none => simpa using h
  | some x => simp

theorem get?_listCritical_other {v : Json} {k : String} (h : "extensions" ≠ k) :
    (listCritical v).get? k = v.get? k := by
  unfold listCritical
  split
  · rfl
  · exact Json.get?_set_ne h _ _

/-- The 0.4.0 vCon with its version set and its two links renamed. -/
def pre (v : Json) : Json :=
  listCritical (rename (rename (v.set "vcon" (.str "0.5.0")) "redacted" "redacted_from")
    "amended" "amended_from")

theorem migrate_eq (v : Json) :
    migrate v = (((pre v).set "dialog" (.arr ((dialogs v).map migrateDialog))).set
      "sessions" (.arr (sessionAll (dialogs v).length :: (dialogs v).mapIdx sessionFor))).set
      "events" (.arr ((dialogs v).mapIdx dialogEvents).flatten) := rfl

/-- A member the migration does not touch. -/
theorem get?_migrate_other {v : Json} {k : String}
    (h1 : "vcon" ≠ k) (h2 : "redacted" ≠ k) (h3 : "redacted_from" ≠ k) (h4 : "amended" ≠ k)
    (h5 : "amended_from" ≠ k) (h6 : "extensions" ≠ k) (h7 : "dialog" ≠ k)
    (h8 : "sessions" ≠ k) (h9 : "events" ≠ k) : (migrate v).get? k = v.get? k := by
  rw [migrate_eq, Json.get?_set_ne h9, Json.get?_set_ne h8, Json.get?_set_ne h7, pre,
    get?_listCritical_other h6, get?_rename_other h4 h5, get?_rename_other h2 h3,
    Json.get?_set_ne h1]

theorem get?_migrate_vcon (v : Json) : (migrate v).get? "vcon" = some (.str "0.5.0") := by
  rw [migrate_eq, Json.get?_set_ne (by decide), Json.get?_set_ne (by decide),
    Json.get?_set_ne (by decide), pre, get?_listCritical_other (by decide),
    get?_rename_other (by decide) (by decide), get?_rename_other (by decide) (by decide),
    Json.get?_set_self]

theorem get?_migrate_redacted (v : Json) : (migrate v).get? "redacted" = none := by
  rw [migrate_eq, Json.get?_set_ne (by decide), Json.get?_set_ne (by decide),
    Json.get?_set_ne (by decide), pre, get?_listCritical_other (by decide),
    get?_rename_other (by decide) (by decide), get?_rename_old (by decide)]

theorem get?_migrate_amended (v : Json) : (migrate v).get? "amended" = none := by
  rw [migrate_eq, Json.get?_set_ne (by decide), Json.get?_set_ne (by decide),
    Json.get?_set_ne (by decide), pre, get?_listCritical_other (by decide),
    get?_rename_old (by decide)]

theorem get?_migrate_redacted_from {v : Json} (h : v.get? "redacted_from" = none) :
    (migrate v).get? "redacted_from" = v.get? "redacted" := by
  rw [migrate_eq, Json.get?_set_ne (by decide), Json.get?_set_ne (by decide),
    Json.get?_set_ne (by decide), pre, get?_listCritical_other (by decide),
    get?_rename_other (by decide) (by decide), get?_rename_new, Json.get?_set_ne (by decide)]
  rw [Json.get?_set_ne (by decide)]; exact h

theorem get?_migrate_amended_from {v : Json} (h : v.get? "amended_from" = none) :
    (migrate v).get? "amended_from" = v.get? "amended" := by
  rw [migrate_eq, Json.get?_set_ne (by decide), Json.get?_set_ne (by decide),
    Json.get?_set_ne (by decide), pre, get?_listCritical_other (by decide), get?_rename_new,
    get?_rename_other (by decide) (by decide), Json.get?_set_ne (by decide)]
  rw [get?_rename_other (by decide) (by decide), Json.get?_set_ne (by decide)]; exact h

theorem get?_migrate_dialog (v : Json) :
    (migrate v).get? "dialog" = some (.arr ((dialogs v).map migrateDialog)) := by
  rw [migrate_eq, Json.get?_set_ne (by decide), Json.get?_set_ne (by decide),
    Json.get?_set_self]

theorem get?_migrate_sessions (v : Json) :
    (migrate v).get? "sessions" =
      some (.arr (sessionAll (dialogs v).length :: (dialogs v).mapIdx sessionFor)) := by
  rw [migrate_eq, Json.get?_set_ne (by decide), Json.get?_set_self]

theorem get?_migrate_events (v : Json) :
    (migrate v).get? "events" = some (.arr ((dialogs v).mapIdx dialogEvents).flatten) := by
  rw [migrate_eq, Json.get?_set_self]

theorem parties_migrate (v : Json) : parties (migrate v) = parties v := by
  simp only [parties, Json.items]
  rw [get?_migrate_other (by decide) (by decide) (by decide) (by decide) (by decide)
    (by decide) (by decide) (by decide) (by decide)]

theorem attachments_migrate (v : Json) : attachments (migrate v) = attachments v := by
  simp only [attachments, Json.items]
  rw [get?_migrate_other (by decide) (by decide) (by decide) (by decide) (by decide)
    (by decide) (by decide) (by decide) (by decide)]

theorem analyses_migrate (v : Json) : analyses (migrate v) = analyses v := by
  simp only [analyses, Json.items]
  rw [get?_migrate_other (by decide) (by decide) (by decide) (by decide) (by decide)
    (by decide) (by decide) (by decide) (by decide)]

theorem dialogs_migrate (v : Json) :
    dialogs (migrate v) = (dialogs v).map migrateDialog := by
  simp only [dialogs, Json.items, get?_migrate_dialog]

theorem sessions_migrate (v : Json) :
    sessions (migrate v) = sessionAll (dialogs v).length :: (dialogs v).mapIdx sessionFor := by
  simp only [sessions, Json.items, get?_migrate_sessions]

theorem events_migrate (v : Json) :
    events (migrate v) = ((dialogs v).mapIdx dialogEvents).flatten := by
  simp only [events, Json.items, get?_migrate_events]

/-! ## Small facts about lookups and index values -/

/-- Whether a value has shape `sh` with every index below `n`. -/
def idxOk (sh : Shape) (n : Nat) (j : Json) : Bool :=
  match idx? sh j with
  | none => false
  | some is => is.all (· < n)

theorem refOk_some {sh : Shape} {n : Nat} {o : Json} {k : String} {j : Json}
    (h : o.get? k = some j) : refOk sh n o k = idxOk sh n j := by
  unfold refOk
  rw [h]
  rfl

theorem refOk_none {sh : Shape} {n : Nat} {o : Json} {k : String}
    (h : o.get? k = none) : refOk sh n o k = true := by
  simp only [refOk, h]

theorem refOk_congr {sh : Shape} {n : Nat} {o o' : Json} {k : String}
    (h : o.get? k = o'.get? k) : refOk sh n o k = refOk sh n o' k := by
  simp only [refOk, h]

theorem refs_none {sh : Shape} {o : Json} {k : String}
    (h : o.get? k = none) : refs sh o k = [] := by
  simp only [refs, h]

theorem natList?_map_natJ (l : List Nat) : natList? (l.map natJ) = some l := by
  induction l with
  | nil => rfl
  | cons a r ih =>
    simp only [natList?, List.map_cons, List.mapM_cons] at ih ⊢
    simp [ih, natJ, Json.asNat?]

theorem idxOk_natsJ {n : Nat} {l : List Nat} (h : ∀ i ∈ l, i < n) :
    idxOk .many n (natsJ l) = true := by
  simp only [idxOk, natsJ, idx?, natList?_map_natJ, List.all_eq_true, decide_eq_true_eq]
  exact h

theorem idxOk_natJ_one {n i : Nat} (h : i < n) : idxOk .one n (natJ i) = true := by
  simp [idxOk, natJ, idx?, h]

theorem idxOk_natJ_either {n i : Nat} (h : i < n) : idxOk .either n (natJ i) = true := by
  simp [idxOk, natJ, idx?, h]

theorem idxOk_natJ_channels {n i : Nat} (h : i < n) : idxOk .channels n (natJ i) = true := by
  simp [idxOk, natJ, idx?, h]

theorem one?_lt {n : Nat} {o : Json} {k : String} {i : Nat}
    (h : refOk .one n o k = true) (hi : one? o k = some i) : i < n := by
  apply refOk_lt h
  unfold one? at hi
  cases hl : refs .one o k with
  | nil => rw [hl] at hi; cases hi
  | cons a r => rw [hl] at hi; cases hi; exact List.mem_cons_self

theorem has_of_hasStr {o : Json} {k : String} (h : o.hasStr k = true) : o.has k = true := by
  unfold Json.hasStr at h
  unfold Json.has
  cases hg : o.get? k with
  | none => rw [hg] at h; cases h
  | some x => rfl

theorem strOrAbsent_of_hasStr {o : Json} {k : String} (h : o.hasStr k = true) :
    o.strOrAbsent k = true := by
  unfold Json.hasStr at h
  unfold Json.strOrAbsent
  cases hg : o.get? k with
  | none => rfl
  | some x => rw [hg] at h; cases x <;> simp_all [Json.isStr]

/-! ## Dialog Objects -/

theorem migrateDialog_gone {d : Json} (h : gone d = true) : migrateDialog d = .obj [] := by
  simp [migrateDialog, h]

theorem get?_migrateDialog_removed (d : Json) {k : String} (hk : k ∈ removedDialog) :
    (migrateDialog d).get? k = none := by
  have hp : "parties" ≠ k := by
    intro e; subst e; revert hk; decide
  unfold migrateDialog
  split
  · rfl
  · split
    · split
      · rw [Json.get?_set_ne hp]; exact Json.get?_eraseAll_of_mem hk _
      · exact Json.get?_eraseAll_of_mem hk _
    · exact Json.get?_eraseAll_of_mem hk _

theorem get?_migrateDialog_other {d : Json} {k : String} (hg : gone d = false)
    (hk : k ∉ removedDialog) (hp : "parties" ≠ k) : (migrateDialog d).get? k = d.get? k := by
  unfold migrateDialog
  simp only [hg, Bool.false_eq_true, ↓reduceIte]
  split
  · split
    · rw [Json.get?_set_ne hp]; exact Json.get?_eraseAll_of_not_mem hk _
    · exact Json.get?_eraseAll_of_not_mem hk _
  · exact Json.get?_eraseAll_of_not_mem hk _

theorem has_migrateDialog_removed (d : Json) {k : String} (hk : k ∈ removedDialog) :
    (migrateDialog d).has k = false := by
  simp only [Json.has, get?_migrateDialog_removed d hk, Option.isSome_none]

theorem has_migrateDialog_other {d : Json} {k : String} (hg : gone d = false)
    (hk : k ∉ removedDialog) (hp : "parties" ≠ k) : (migrateDialog d).has k = d.has k := by
  simp only [Json.has, get?_migrateDialog_other hg hk hp]

theorem type_migrateDialog {d : Json} (hg : gone d = false) :
    (migrateDialog d).get? "type" = d.get? "type" :=
  get?_migrateDialog_other hg (by decide) (by decide)

theorem migrateDialog_parties {d : Json} {n : Nat} (h1 : refOk .channels n d "parties" = true)
    (h2 : refOk .one n d "originator" = true) :
    refOk .channels n (migrateDialog d) "parties" = true := by
  have keep : refOk .channels n (d.eraseAll removedDialog) "parties" = true := by
    rw [refOk_congr (Json.get?_eraseAll_of_not_mem (by decide) d)]; exact h1
  unfold migrateDialog
  split
  · exact refOk_none rfl
  · split
    · split
      · rename_i p hp
        rw [refOk_some (Json.get?_set_self _ _ _)]
        apply idxOk_natJ_channels
        unfold sender at hp
        split at hp
        · rename_i o ho
          cases hp
          exact one?_lt h2 ho
        · apply refOk_lt h1
          cases hl : refs .channels d "parties" with
          | nil => rw [hl] at hp; cases hp
          | cons a r => rw [hl] at hp; cases hp; exact List.mem_cons_self
      · exact keep
    · exact keep

theorem all_dialogs_migrate {v : Json} {P : Json → Bool}
    (h : ∀ d ∈ dialogs v, P (migrateDialog d) = true) :
    (dialogs (migrate v)).all P = true := by
  rw [dialogs_migrate]
  simpa [List.all_eq_true] using h

/-! ## Session Objects -/

theorem get?_sessionAll_dialog (n : Nat) :
    (sessionAll n).get? "dialog" = some (natsJ (List.range n)) := by
  simp [sessionAll, Json.get?, lookup]

theorem get?_sessionAll_other {n : Nat} {k : String} (h : "dialog" ≠ k) :
    (sessionAll n).get? k = none := by
  simp [sessionAll, Json.get?, lookup, h]

theorem get?_sessionFor_dialog (i : Nat) (d : Json) :
    (sessionFor i d).get? "dialog" = some (natsJ (sessionDialogs i d)) := by
  simp [sessionFor, Json.get?, lookup]

theorem get?_sessionFor_parties (i : Nat) (d : Json) :
    (sessionFor i d).get? "parties" = some (natsJ (refs .channels d "parties")) := by
  simp [sessionFor, Json.get?, lookup]

theorem get?_sessionFor_originator (i : Nat) (d : Json) :
    (sessionFor i d).get? "originator" = (one? d "originator").map natJ := by
  cases h : one? d "originator" <;> simp [sessionFor, Json.get?, lookup, opt, h]

theorem get?_sessionFor_sessions (i : Nat) (d : Json) :
    (sessionFor i d).get? "sessions" = none := by
  cases h : one? d "originator" <;> simp [sessionFor, Json.get?, lookup, opt, h]

/-- Every Session Object of the migrated vCon is the one for all Dialog
Objects or the one of a Dialog Object. -/
theorem mem_sessions_migrate {v : Json} {s : Json} (h : s ∈ sessions (migrate v)) :
    s = sessionAll (dialogs v).length ∨
      ∃ i, ∃ hi : i < (dialogs v).length, s = sessionFor i (dialogs v)[i] := by
  rw [sessions_migrate, List.mem_cons] at h
  rcases h with h | h
  · exact .inl h
  · obtain ⟨i, hi, rfl⟩ := List.mem_mapIdx.mp h
    exact .inr ⟨i, hi, rfl⟩

theorem length_sessions_migrate (v : Json) :
    (sessions (migrate v)).length = (dialogs v).length + 1 := by
  simp [sessions_migrate]

theorem length_dialogs_migrate (v : Json) :
    (dialogs (migrate v)).length = (dialogs v).length := by
  simp [dialogs_migrate]

/-! ## Event Objects -/

/-- What every Event Object the migration writes satisfies: each per-event
condition of the Event Object rules, for `nS` Session Objects and `nP` Party
Objects. -/
structure EventGood (nS nP : Nat) (e : Json) : Prop where
  type : e.hasStr "type" = true
  time : e.hasStr "time" = true
  notContributors : kindOf e ≠ .channelContributors
  cSessions : (cell (kindOf e) "sessions").ok (e.has "sessions") = true
  cParty : (cell (kindOf e) "party").ok (e.has "party") = true
  cChannel : (cell (kindOf e) "channel").ok (e.has "channel") = true
  cContributors : (cell (kindOf e) "contributors").ok (e.has "contributors") = true
  cButton : (cell (kindOf e) "button").ok (e.has "button") = true
  cTransferee : (cell (kindOf e) "transferee").ok (e.has "transferee") = true
  cTarget : (cell (kindOf e) "transfer_target").ok (e.has "transfer_target") = true
  cConsultation : (cell (kindOf e) "consultation").ok (e.has "consultation") = true
  cTargetSession : (cell (kindOf e) "target_session").ok (e.has "target_session") = true
  single : (!(kindOf e).isTransfer ||
    match e.get? "sessions" with
    | none => true
    | some j => (idx? .one j).isSome) = true
  noDialog : e.get? "dialog" = none
  noContributors : e.get? "contributors" = none
  rSessions : refOk .either nS e "sessions" = true
  rParty : refOk .one nP e "party" = true
  rTransferee : refOk .one nP e "transferee" = true
  rTarget : refOk .one nP e "transfer_target" = true
  rConsultation : refOk .one nS e "consultation" = true
  rTargetSession : refOk .one nS e "target_session" = true

theorem kindOf_obj_type (t : String) (r : List (String × Json)) :
    kindOf (.obj (("type", .str t) :: r)) = kindOfType t := by
  simp [kindOf, Json.get?, lookup]

/-- Closes a goal about the members of a literal object. -/
local macro "members" : tactic =>
  `(tactic| simp [Json.hasStr, Json.has, Json.get?, lookup, cell, Cell.ok, Kind.isTransfer,
      cellPresence, cellDialog, cellChannel, cellContributors, cellButton, cellTransferee,
      cellTarget, cellConsultation, cellTargetSession, idx?, natJ, opt])

local macro "absent" : tactic =>
  `(tactic| exact refOk_none (by simp [Json.get?, lookup, opt]))

theorem partyEvent_good {nS nP s : Nat} {t tm : String} {j : Json}
    (ht : kindOfType t = .party) (hs : s < nS) (hj : idxOk .one nP j = true) :
    EventGood nS nP
      (.obj [("type", .str t), ("time", .str tm), ("sessions", natJ s), ("party", j)]) := by
  refine
    { type := by members, time := by members, notContributors := ?_,
      cSessions := ?_, cParty := ?_, cChannel := ?_, cContributors := ?_, cButton := ?_,
      cTransferee := ?_, cTarget := ?_, cConsultation := ?_, cTargetSession := ?_,
      single := ?_, noDialog := by members, noContributors := by members,
      rSessions := ?_, rParty := ?_, rTransferee := by absent, rTarget := by absent,
      rConsultation := by absent, rTargetSession := by absent }
  all_goals try (rw [kindOf_obj_type, ht]; members)
  · rw [refOk_some (j := natJ s) (by simp [Json.get?, lookup])]; exact idxOk_natJ_either hs
  · rw [refOk_some (j := j) (by simp [Json.get?, lookup])]; exact hj

theorem keyEvent_good {nS nP s : Nat} {t tm : String} {j b : Json}
    (ht : kindOfType t = .key) (hs : s < nS) (hj : idxOk .one nP j = true) :
    EventGood nS nP
      (.obj [("type", .str t), ("time", .str tm), ("sessions", natJ s), ("party", j),
        ("button", b)]) := by
  refine
    { type := by members, time := by members, notContributors := ?_,
      cSessions := ?_, cParty := ?_, cChannel := ?_, cContributors := ?_, cButton := ?_,
      cTransferee := ?_, cTarget := ?_, cConsultation := ?_, cTargetSession := ?_,
      single := ?_, noDialog := by members, noContributors := by members,
      rSessions := ?_, rParty := ?_, rTransferee := by absent, rTarget := by absent,
      rConsultation := by absent, rTargetSession := by absent }
  all_goals try (rw [kindOf_obj_type, ht]; members)
  · rw [refOk_some (j := natJ s) (by simp [Json.get?, lookup])]; exact idxOk_natJ_either hs
  · rw [refOk_some (j := j) (by simp [Json.get?, lookup])]; exact hj

local macro "viaNat" n:term "," h:term : tactic =>
  `(tactic| (rw [refOk_some (j := natJ $n) (by simp [Json.get?, lookup, opt])]
             first | exact idxOk_natJ_one $h | exact idxOk_natJ_either $h))

local macro "viaJson" j:term "," h:term : tactic =>
  `(tactic| (rw [refOk_some (j := $j) (by simp [Json.get?, lookup, opt])]; exact $h))

theorem kindOfType_cs : kindOfType "consultation-start" = .consultationStart := by decide
theorem kindOfType_ct : kindOfType "consultative-transfer" = .consultativeTransfer := by decide
theorem kindOfType_bt : kindOfType "blind-transfer" = .blindTransfer := by decide
theorem kindOfType_ta : kindOfType "transfer-abandoned" = .transferAbandoned := by decide

theorem consultationStart_good {nS nP s t c : Nat} {tm : String} {jp je : Json}
    (hs : s < nS) (hp : idxOk .one nP jp = true) (he : idxOk .one nP je = true)
    (ht : t < nP) (hc : c < nS) :
    EventGood nS nP
      (.obj (("type", .str "consultation-start") ::
        ([("time", .str tm), ("sessions", natJ s), ("party", jp), ("transferee", je)] ++
          opt "transfer_target" ((some t).map natJ) ++ opt "consultation" ((some c).map natJ) ++
          opt "target_session" ((none : Option Nat).map natJ)))) := by
  refine
    { type := by members, time := by members, notContributors := ?_,
      cSessions := ?_, cParty := ?_, cChannel := ?_, cContributors := ?_, cButton := ?_,
      cTransferee := ?_, cTarget := ?_, cConsultation := ?_, cTargetSession := ?_,
      single := ?_, noDialog := by members, noContributors := by members,
      rSessions := by viaNat s, hs, rParty := by viaJson jp, hp, rTransferee := by viaJson je, he,
      rTarget := by viaNat t, ht, rConsultation := by viaNat c, hc, rTargetSession := by absent }
  all_goals (rw [kindOf_obj_type, kindOfType_cs]; members)

theorem consultativeTransfer_good {nS nP s t c g : Nat} {tm : String} {jp je : Json}
    (hs : s < nS) (hp : idxOk .one nP jp = true) (he : idxOk .one nP je = true)
    (ht : t < nP) (hc : c < nS) (hg : g < nS) :
    EventGood nS nP
      (.obj (("type", .str "consultative-transfer") ::
        ([("time", .str tm), ("sessions", natJ s), ("party", jp), ("transferee", je)] ++
          opt "transfer_target" ((some t).map natJ) ++ opt "consultation" ((some c).map natJ) ++
          opt "target_session" ((some g).map natJ)))) := by
  refine
    { type := by members, time := by members, notContributors := ?_,
      cSessions := ?_, cParty := ?_, cChannel := ?_, cContributors := ?_, cButton := ?_,
      cTransferee := ?_, cTarget := ?_, cConsultation := ?_, cTargetSession := ?_,
      single := ?_, noDialog := by members, noContributors := by members,
      rSessions := by viaNat s, hs, rParty := by viaJson jp, hp, rTransferee := by viaJson je, he,
      rTarget := by viaNat t, ht, rConsultation := by viaNat c, hc, rTargetSession := by viaNat g, hg }
  all_goals (rw [kindOf_obj_type, kindOfType_ct]; members)

theorem blindTransfer_good {nS nP s t g : Nat} {tm : String} {jp je : Json}
    (hs : s < nS) (hp : idxOk .one nP jp = true) (he : idxOk .one nP je = true)
    (ht : t < nP) (hg : g < nS) :
    EventGood nS nP
      (.obj (("type", .str "blind-transfer") ::
        ([("time", .str tm), ("sessions", natJ s), ("party", jp), ("transferee", je)] ++
          opt "transfer_target" ((some t).map natJ) ++
          opt "consultation" ((none : Option Nat).map natJ) ++
          opt "target_session" ((some g).map natJ)))) := by
  refine
    { type := by members, time := by members, notContributors := ?_,
      cSessions := ?_, cParty := ?_, cChannel := ?_, cContributors := ?_, cButton := ?_,
      cTransferee := ?_, cTarget := ?_, cConsultation := ?_, cTargetSession := ?_,
      single := ?_, noDialog := by members, noContributors := by members,
      rSessions := by viaNat s, hs, rParty := by viaJson jp, hp, rTransferee := by viaJson je, he,
      rTarget := by viaNat t, ht, rConsultation := by absent, rTargetSession := by viaNat g, hg }
  all_goals (rw [kindOf_obj_type, kindOfType_bt]; members)

theorem transferAbandoned_good {nS nP s : Nat} {tm : String} {jp je : Json}
    {tt cc : Option Nat}
    (hs : s < nS) (hp : idxOk .one nP jp = true) (he : idxOk .one nP je = true)
    (ht : ∀ t, tt = some t → t < nP) (hc : ∀ c, cc = some c → c < nS) :
    EventGood nS nP
      (.obj (("type", .str "transfer-abandoned") ::
        ([("time", .str tm), ("sessions", natJ s), ("party", jp), ("transferee", je)] ++
          opt "transfer_target" (tt.map natJ) ++ opt "consultation" (cc.map natJ) ++
          opt "target_session" ((none : Option Nat).map natJ)))) := by
  have rs : ∀ o : Json, o.get? "sessions" = some (natJ s) → refOk .either nS o "sessions" = true :=
    fun o h => by rw [refOk_some h]; exact idxOk_natJ_either hs
  have rp : ∀ o : Json, o.get? "party" = some jp → refOk .one nP o "party" = true :=
    fun o h => by rw [refOk_some h]; exact hp
  have re : ∀ o : Json, o.get? "transferee" = some je → refOk .one nP o "transferee" = true :=
    fun o h => by rw [refOk_some h]; exact he
  cases tt with
  | none =>
    cases cc with
    | none =>
      refine
        { type := by members, time := by members, notContributors := ?_,
          cSessions := ?_, cParty := ?_, cChannel := ?_, cContributors := ?_, cButton := ?_,
          cTransferee := ?_, cTarget := ?_, cConsultation := ?_, cTargetSession := ?_,
          single := ?_, noDialog := by members, noContributors := by members,
          rSessions := rs _ (by members), rParty := rp _ (by members),
          rTransferee := re _ (by members),
          rTarget := by absent, rConsultation := by absent, rTargetSession := by absent }
      all_goals (rw [kindOf_obj_type, kindOfType_ta]; members)
    | some c =>
      refine
        { type := by members, time := by members, notContributors := ?_,
          cSessions := ?_, cParty := ?_, cChannel := ?_, cContributors := ?_, cButton := ?_,
          cTransferee := ?_, cTarget := ?_, cConsultation := ?_, cTargetSession := ?_,
          single := ?_, noDialog := by members, noContributors := by members,
          rSessions := rs _ (by members), rParty := rp _ (by members),
          rTransferee := re _ (by members),
          rTarget := by absent, rConsultation := by viaNat c, (hc c rfl),
          rTargetSession := by absent }
      all_goals (rw [kindOf_obj_type, kindOfType_ta]; members)
  | some t =>
    cases cc with
    | none =>
      refine
        { type := by members, time := by members, notContributors := ?_,
          cSessions := ?_, cParty := ?_, cChannel := ?_, cContributors := ?_, cButton := ?_,
          cTransferee := ?_, cTarget := ?_, cConsultation := ?_, cTargetSession := ?_,
          single := ?_, noDialog := by members, noContributors := by members,
          rSessions := rs _ (by members), rParty := rp _ (by members),
          rTransferee := re _ (by members),
          rTarget := by viaNat t, (ht t rfl), rConsultation := by absent,
          rTargetSession := by absent }
      all_goals (rw [kindOf_obj_type, kindOfType_ta]; members)
    | some c =>
      refine
        { type := by members, time := by members, notContributors := ?_,
          cSessions := ?_, cParty := ?_, cChannel := ?_, cContributors := ?_, cButton := ?_,
          cTransferee := ?_, cTarget := ?_, cConsultation := ?_, cTargetSession := ?_,
          single := ?_, noDialog := by members, noContributors := by members,
          rSessions := rs _ (by members), rParty := rp _ (by members),
          rTransferee := re _ (by members),
          rTarget := by viaNat t, (ht t rfl), rConsultation := by viaNat c, (hc c rfl),
          rTargetSession := by absent }
      all_goals (rw [kindOf_obj_type, kindOfType_ta]; members)

theorem historyEvent_good {nS nP i : Nat} {ph : Json} (hi : sessionOf i < nS)
    (hP : ph.has "party" = true) (hR : refOk .one nP ph "party" = true)
    (hT : ph.hasStr "time" = true) (hE : history04Event ph = true) :
    EventGood nS nP (historyEvent i ph) := by
  cases hev : ph.get? "event" with
  | none => simp [history04Event, hev] at hE
  | some x =>
    cases x with
    | str t =>
      cases htm : ph.get? "time" with
      | none => simp [Json.hasStr, htm] at hT
      | some y =>
        cases y with
        | str tm =>
          cases hpt : ph.get? "party" with
          | none => simp [Json.has, hpt] at hP
          | some j =>
            have hj : idxOk .one nP j = true := by rw [← refOk_some hpt]; exact hR
            simp only [history04Event, hev, Bool.or_eq_true, Bool.and_eq_true] at hE
            rcases hE with hpty | ⟨hkey, hb⟩
            · have hk : kindOfType t = .party := by simp only [kindOfType, hpty, ↓reduceIte]
              have nk : keyEventTypes.contains t = false := by
                simp only [partyEventTypes, List.contains_iff_mem, List.mem_cons,
                  List.not_mem_nil, or_false] at hpty
                rcases hpty with rfl | rfl | rfl | rfl | rfl | rfl <;> decide
              have nk' : t ∉ keyEventTypes := by simpa using nk
              have form : historyEvent i ph =
                  .obj [("type", .str t), ("time", .str tm), ("sessions", natJ (sessionOf i)),
                    ("party", j)] := by
                simp [historyEvent, opt, isKeyEvent, hev, htm, hpt, nk']
              rw [form]
              exact partyEvent_good hk hi hj
            · cases hbt : ph.get? "button" with
              | none => simp [Json.has, hbt] at hb
              | some b =>
                have np : partyEventTypes.contains t = false := by
                  simp only [keyEventTypes, List.contains_iff_mem, List.mem_cons,
                    List.not_mem_nil, or_false] at hkey
                  rcases hkey with rfl | rfl <;> decide
                have hk : kindOfType t = .key := by
                  simp only [kindOfType, np, hkey, ↓reduceIte, Bool.false_eq_true]
                have hkey' : t ∈ keyEventTypes := by simpa using hkey
                have form : historyEvent i ph =
                    .obj [("type", .str t), ("time", .str tm), ("sessions", natJ (sessionOf i)),
                      ("party", j), ("button", b)] := by
                  simp [historyEvent, opt, isKeyEvent, hev, htm, hpt, hbt, hkey']
                rw [form]
                exact keyEvent_good hk hi hj
        | _ => simp [Json.hasStr, htm] at hT
    | _ => simp [history04Event, hev] at hE

theorem one?_of_has {n : Nat} {o : Json} {k : String} (hh : o.has k = true)
    (hr : refOk .one n o k = true) : ∃ i, one? o k = some i ∧ i < n := by
  cases hg : o.get? k with
  | none => simp [Json.has, hg] at hh
  | some j =>
    rw [refOk_some hg] at hr
    cases j with
    | num m =>
      cases m with
      | ofNat a =>
        refine ⟨a, by simp [one?, refs, hg, idx?], ?_⟩
        simpa [idxOk, idx?] using hr
      | negSucc a => simp [idxOk, idx?] at hr
    | _ => simp [idxOk, idx?] at hr

theorem transferEvents_good {nS nP nD : Nat} {d : Json} (hS : nS = nD + 1)
    (hstart : d.hasStr "start" = true) (hhp : d.has "transferor" = true)
    (hhe : d.has "transferee" = true) (hho : d.has "original" = true)
    (rp : refOk .one nP d "transferor" = true) (re : refOk .one nP d "transferee" = true)
    (rt : refOk .one nP d "transfer_target" = true) (ro : refOk .one nD d "original" = true)
    (rc : refOk .one nD d "consultation" = true) (rg : refOk .one nD d "target_dialog" = true) :
    ∀ e ∈ transferEvents d, EventGood nS nP e := by
  subst hS
  obtain ⟨o, ho, hol⟩ := one?_of_has hho ro
  cases hst : d.get? "start" with
  | none => simp [Json.hasStr, hst] at hstart
  | some y =>
    cases y with
    | str tm =>
      cases hgp : d.get? "transferor" with
      | none => simp [Json.has, hgp] at hhp
      | some jp =>
        cases hge : d.get? "transferee" with
        | none => simp [Json.has, hge] at hhe
        | some je =>
          have hp : idxOk .one nP jp = true := by rw [← refOk_some hgp]; exact rp
          have he : idxOk .one nP je = true := by rw [← refOk_some hge]; exact re
          have hs : sessionOf o < nD + 1 := by simp only [sessionOf]; omega
          have base : transferBase d =
              [("time", .str tm), ("sessions", natJ (sessionOf o)), ("party", jp),
                ("transferee", je)] := by
            simp [transferBase, opt, hst, ho, hgp, hge]
          have ab : ∀ (tt cc : Option Nat), (∀ t, tt = some t → t < nP) →
              (∀ c, cc = some c → c < nD + 1) →
              EventGood (nD + 1) nP (transferEvent d "transfer-abandoned" tt cc none) := by
            intro tt cc h1 h2
            rw [transferEvent, base]
            exact transferAbandoned_good hs hp he h1 h2
          intro e hmem
          cases htt : one? d "transfer_target" with
          | none =>
            have : e = transferEvent d "transfer-abandoned" none
                ((one? d "consultation").map sessionOf) none := by
              simpa [transferEvents, htt] using hmem
            rw [this]
            refine ab _ _ (fun t ht => by cases ht) ?_
            intro c hc
            cases hcc : one? d "consultation" with
            | none => rw [hcc] at hc; cases hc
            | some c' =>
              rw [hcc] at hc; cases hc
              have := one?_lt rc hcc
              simp only [sessionOf]; omega
          | some t =>
            have ht := one?_lt rt htt
            cases htd : one? d "target_dialog" with
            | none =>
              have : e = transferEvent d "transfer-abandoned" (some t)
                  ((one? d "consultation").map sessionOf) none := by
                simpa [transferEvents, htt, htd] using hmem
              rw [this]
              refine ab _ _ (fun t' ht' => by cases ht'; exact ht) ?_
              intro c hc
              cases hcc : one? d "consultation" with
              | none => rw [hcc] at hc; cases hc
              | some c' =>
                rw [hcc] at hc; cases hc
                have := one?_lt rc hcc
                simp only [sessionOf]; omega
            | some g =>
              have hg : sessionOf g < nD + 1 := by
                have := one?_lt rg htd
                simp only [sessionOf]; omega
              cases hcc : one? d "consultation" with
              | none =>
                have : e = transferEvent d "blind-transfer" (some t) none (some (sessionOf g)) := by
                  simpa [transferEvents, htt, htd, hcc] using hmem
                rw [this, transferEvent, base]
                exact blindTransfer_good hs hp he ht hg
              | some c =>
                have hc : sessionOf c < nD + 1 := by
                  have := one?_lt rc hcc
                  simp only [sessionOf]; omega
                have : e = transferEvent d "consultation-start" (some t) (some (sessionOf c)) none ∨
                    e = transferEvent d "consultative-transfer" (some t) (some (sessionOf c))
                      (some (sessionOf g)) := by
                  simpa [transferEvents, htt, htd, hcc] using hmem
                rcases this with this | this
                · rw [this, transferEvent, base]
                  exact consultationStart_good hs hp he ht hc
                · rw [this, transferEvent, base]
                  exact consultativeTransfer_good hs hp he ht hc hg
    | _ => simp [Json.hasStr, hst] at hstart

/-- Every Event Object the migration writes is well formed. -/
theorem events_good {supported : List String} {v : Json} (h4 : Valid04 supported v)
    (hm : migratable v = true) :
    ∀ e ∈ events (migrate v), EventGood ((dialogs v).length + 1) (parties v).length e := by
  intro e he
  rw [events_migrate] at he
  obtain ⟨l, hl, hel⟩ := List.mem_flatten.mp he
  obtain ⟨i, hi, rfl⟩ := List.mem_mapIdx.mp hl
  have hd : (dialogs v)[i] ∈ dialogs v := List.getElem_mem hi
  generalize (dialogs v)[i] = d at hd hel
  rcases List.mem_append.mp hel with h1 | h2
  · obtain ⟨ph, hph, rfl⟩ := List.mem_map.mp h1
    have H := h4.dialogHistory
    simp only [dialog04History, List.all_eq_true, Bool.and_eq_true] at H
    obtain ⟨⟨⟨hP, hR⟩, hT⟩, hE⟩ := (H d hd).2 ph hph
    exact historyEvent_good (by simp only [sessionOf]; omega) hP hR hT hE
  · cases htr : d.strIs "type" "transfer" with
    | false => simp [htr] at h2
    | true =>
      simp only [htr, ↓reduceIte] at h2
      have D := hm
      simp only [migratable, Bool.and_eq_true, List.all_eq_true, Bool.or_eq_true,
        Bool.not_eq_true'] at D
      have T7 := D.2 d hd
      rw [htr] at T7
      simp only [Bool.true_eq_false, false_or] at T7
      obtain ⟨⟨⟨hstart, hhp⟩, hhe⟩, hho⟩ := T7
      have T := h4.dialogTransfer
      simp only [dialog04Transfer, List.all_eq_true, Bool.and_eq_true] at T
      obtain ⟨⟨⟨⟨⟨re, rp⟩, rt⟩, ro⟩, rc⟩, rg⟩ := T d hd
      exact transferEvents_good rfl hstart hhp hhe hho rp re rt ro rc rg e h2

/-! ## The rules, one by one -/

theorem isObj_of_hasStr {o : Json} {k : String} (h : o.hasStr k = true) : o.isObj = true := by
  cases o <;> simp [Json.hasStr, Json.get?, Json.members, lookup] at h ⊢
  rfl

theorem isObj_migrateDialog (d : Json) : (migrateDialog d).isObj = true := by
  unfold migrateDialog
  split
  · rfl
  · split
    · split <;> rfl
    · rfl

theorem get?_none_of_has {o : Json} {k : String} (h : o.has k = false) : o.get? k = none := by
  simpa [Json.has] using h

theorem strList?_map_str (l : List String) : (Json.arr (l.map .str)).strList? = some l := by
  simp only [Json.strList?]
  induction l with
  | nil => rfl
  | cons a r ih => simp [List.mapM_cons, ih]

theorem items_sessions_nil {v s : Json} (hs : s ∈ sessions (migrate v)) :
    s.items "sessions" = [] := by
  rcases mem_sessions_migrate hs with rfl | ⟨i, hi, rfl⟩
  · simp [Json.items, get?_sessionAll_other]
  · simp [Json.items, get?_sessionFor_sessions]

theorem noSelfFrom_of_absent {l : List Json} (h : ∀ a ∈ l, a.get? "analysis" = none) (n : Nat) :
    noSelfFrom n l = true := by
  induction l generalizing n with
  | nil => rfl
  | cons a r ih =>
    simp only [noSelfFrom, Bool.and_eq_true, Bool.not_eq_true']
    refine ⟨?_, ih (fun x hx => h x (List.mem_cons_of_mem _ hx)) _⟩
    simp [refs_none (h a List.mem_cons_self)]

theorem cell_dialog_ok {k : Kind} (h : k ≠ .channelContributors) (b : Bool) :
    (cell k "dialog").ok b = true := by
  cases k <;> simp [cell, cellDialog, Cell.ok] at h ⊢

/-- The members of the top-level object, other than `extensions`, that the
steps before `listCritical` leave alone. -/
theorem get?_renamed {v : Json} {k : String}
    (h1 : "vcon" ≠ k) (h2 : "redacted" ≠ k) (h3 : "redacted_from" ≠ k) (h4 : "amended" ≠ k)
    (h5 : "amended_from" ≠ k) :
    (rename (rename (v.set "vcon" (.str "0.5.0")) "redacted" "redacted_from")
      "amended" "amended_from").get? k = v.get? k := by
  rw [get?_rename_other h4 h5, get?_rename_other h2 h3, Json.get?_set_ne h1]

theorem get?_migrate_extensions (v : Json) :
    (migrate v).get? "extensions" =
      if (v.names "critical").isEmpty then v.get? "extensions"
      else some (.arr (((v.names "extensions") ++
        (v.names "critical").filter fun c => !(v.names "extensions").contains c).map .str)) := by
  rw [migrate_eq, Json.get?_set_ne (by decide), Json.get?_set_ne (by decide),
    Json.get?_set_ne (by decide), pre]
  generalize hw : rename (rename (v.set "vcon" (.str "0.5.0")) "redacted" "redacted_from")
    "amended" "amended_from" = w
  have hx : w.get? "extensions" = v.get? "extensions" := by
    rw [← hw]; exact get?_renamed (by decide) (by decide) (by decide) (by decide) (by decide)
  have hk : w.get? "critical" = v.get? "critical" := by
    rw [← hw]; exact get?_renamed (by decide) (by decide) (by decide) (by decide) (by decide)
  have hc : w.names "critical" = v.names "critical" := by simp only [Json.names, hk]
  have he : w.names "extensions" = v.names "extensions" := by simp only [Json.names, hx]
  unfold listCritical
  rw [hc, he]
  cases hE : (v.names "critical").isEmpty
  · simp only [Bool.false_eq_true, ↓reduceIte]; exact Json.get?_set_self _ _ _
  · simp only [↓reduceIte]; exact hx

theorem names_extensions_migrate (v : Json) :
    (migrate v).names "extensions" =
      if (v.names "critical").isEmpty then v.names "extensions"
      else (v.names "extensions") ++
        (v.names "critical").filter fun c => !(v.names "extensions").contains c := by
  have : (migrate v).names "extensions" =
      match (migrate v).get? "extensions" with
      | some x => x.strList?.getD []
      | none => [] := rfl
  rw [this, get?_migrate_extensions]
  cases hE : (v.names "critical").isEmpty
  · simp only [Bool.false_eq_true, ↓reduceIte, strList?_map_str, Option.getD_some]
  · simp only [↓reduceIte]; rfl

local macro "same" k:term : term =>
  `(get?_migrate_other (k := $k) (by decide) (by decide) (by decide) (by decide) (by decide)
      (by decide) (by decide) (by decide) (by decide))

/-- Every rule of 0.5.0 holds of the migrated vCon. -/
theorem migrate_holds {supported : List String} {v : Json} (h4 : Valid04 supported v)
    (hm : migratable v = true) : Holds supported (migrate v) := by
  have D := hm
  simp only [migratable, Bool.and_eq_true, List.all_eq_true, Bool.not_eq_true'] at D
  obtain ⟨⟨⟨⟨⟨⟨d1, d2⟩, d3⟩, d4⟩, d5⟩, d6⟩, _⟩ := D
  have g1 : v.get? "redacted_from" = none := get?_none_of_has d1
  have g2 : v.get? "amended_from" = none := get?_none_of_has d2
  have E : ∀ e ∈ events (migrate v),
      EventGood (sessions (migrate v)).length (parties (migrate v)).length e := by
    rw [length_sessions_migrate, parties_migrate]; exact events_good h4 hm
  have DT := h4.dialogTypeStr
  simp only [dialog04Type, List.all_eq_true] at DT
  have DP := h4.dialogParties
  simp only [dialogParties, List.all_eq_true] at DP
  have DO := h4.dialogOriginator
  simp only [dialog04Originator, List.all_eq_true] at DO
  have DR := h4.dialogRecordings
  simp only [dialog04Recordings, List.all_eq_true] at DR
  have F := h4.form
  simp only [form04, Bool.and_eq_true, Bool.not_eq_true'] at F
  refine
    { form := ?_, r_4_1_1_present := ?_, r_4_1_1_value := ?_, r_4_1_2_present := ?_,
      r_4_1_2_type := ?_, r_4_1_3_type := ?_, r_4_1_4_type := ?_,
      r_4_1_3_critical_subset := ?_, r_2_5_critical_refuse := ?_, r_4_1_5_present := ?_,
      r_4_1_5_type := ?_, r_4_1_6_type := ?_, r_4_1_8_exclusive := ?_,
      r_4_1_8_from_type := ?_, r_4_1_8_from_hash := ?_, r_4_1_9_from_uuid := ?_,
      r_4_1_9_from_hash := ?_, r_4_1_8_renamed := ?_, r_4_1_9_renamed := ?_,
      r_7_3_2_group_reserved := ?_, r_4_1_10_type := ?_, r_4_1_11_type := ?_,
      r_4_1_12_type := ?_, r_4_1_13_type := ?_, r_4_1_14_type := ?_, r_4_1_15_type := ?_,
      r_4_1_10_session_must := ?_, r_4_2_3_range := ?_, r_4_2_4_range := ?_,
      r_4_2_6_type := ?_, r_4_2_7_range := ?_, r_4_2_8_session := ?_,
      r_4_2_8_type := ?_,
      r_4_3_1_type := List.all_eq_true.mpr fun e he => (E e he).type,
      r_4_3_2_time := List.all_eq_true.mpr fun e he => (E e he).time,
      r_4_3_3_present := List.all_eq_true.mpr fun e he => (E e he).cSessions,
      r_4_3_3_single := List.all_eq_true.mpr fun e he => (E e he).single,
      r_4_3_3_range := ?_,
      r_4_3_4_party := List.all_eq_true.mpr fun e he => (E e he).cParty,
      r_4_3_4_range := ?_,
      r_4_3_5_dialog := List.all_eq_true.mpr fun e he =>
        cell_dialog_ok (E e he).notContributors _,
      r_4_3_5_range := ?_, r_4_3_5_recording := ?_,
      r_4_3_6_present := List.all_eq_true.mpr fun e he => (E e he).cChannel,
      r_4_3_7_contributors := List.all_eq_true.mpr fun e he => (E e he).cContributors,
      r_4_3_7_range := ?_,
      r_4_3_8_button := List.all_eq_true.mpr fun e he => (E e he).cButton,
      r_4_3_9_transferee := List.all_eq_true.mpr fun e he => (E e he).cTransferee,
      r_4_3_9_range := ?_,
      r_4_3_10_target := List.all_eq_true.mpr fun e he => (E e he).cTarget,
      r_4_3_10_range := ?_,
      r_4_3_11_consultation := List.all_eq_true.mpr fun e he => (E e he).cConsultation,
      r_4_3_11_range := ?_,
      r_4_3_12_target_session := List.all_eq_true.mpr fun e he => (E e he).cTargetSession,
      r_4_3_12_range := ?_,
      r_4_5_1_empty := ?_, r_4_5_1_type := ?_, r_4_5_removed_transfer := ?_,
      r_4_5_removed_set := ?_, r_4_5_removed_history := ?_, r_4_5_removed_originator := ?_,
      r_4_5_4_range := ?_, r_4_5_1_table5_x := ?_, r_4_5_8_must := ?_,
      r_4_6_3_party := ?_, r_4_6_3_range := ?_, r_4_6_4_either := ?_, r_4_6_4_range := ?_,
      r_4_6_5_range := ?_, r_4_7_2_range := ?_, r_4_7_3_range := ?_, r_4_7_4_range := ?_,
      r_4_7_5_range := ?_, r_4_7_5_no_self := ?_, r_4_7_8_vendor := ?_ }
  -- §6.4 the form
  · rw [classify_one_iff]
    refine ⟨?_, fun g hg => ?_⟩
    · simp [marked, unsignedMarkers, Json.has, get?_migrate_sessions]
    · cases g with
      | unsigned => exact absurd rfl hg
      | signed =>
        have := F.1.2
        simp only [marked, Json.has] at this ⊢
        rw [same "payload", same "signatures"]; exact this
      | encrypted =>
        have := F.2
        simp only [marked, Json.has] at this ⊢
        rw [same "ciphertext", same "recipients"]; exact this
  -- §4.1.1
  · simp [vconPresent, Json.has, get?_migrate_vcon]
  · simp [vconValue, Json.strIs, get?_migrate_vcon]
  -- §4.1.2
  · have := h4.uuidPresent
    simp only [uuidPresent, Json.has] at this ⊢
    rw [same "uuid"]; exact this
  · have := h4.uuidType
    simp only [uuidType, Json.strOrAbsent] at this ⊢
    rw [same "uuid"]; exact this
  -- §4.1.3 type
  · simp only [extensionsType, Json.strArrOrAbsent]
    rw [get?_migrate_extensions]
    cases hE : (v.names "critical").isEmpty
    · simp only [Bool.false_eq_true, ↓reduceIte, strList?_map_str, Option.isSome_some]
    · simp only [↓reduceIte]
      have := h4.extensionsType
      simp only [extensionsType, Json.strArrOrAbsent] at this
      exact this
  -- §4.1.4 type
  · have := h4.criticalType
    simp only [criticalType, Json.strArrOrAbsent] at this ⊢
    rw [same "critical"]; exact this
  -- §4.1.3 critical within extensions
  · have hc : (migrate v).names "critical" = v.names "critical" := by
      simp only [Json.names, same "critical"]
    simp only [criticalSubset, List.all_eq_true, List.contains_iff_mem]
    rw [hc, names_extensions_migrate]
    intro c hmem
    cases hE : (v.names "critical").isEmpty
    · simp only [Bool.false_eq_true, ↓reduceIte, List.mem_append, List.mem_filter,
        Bool.not_eq_true', List.contains_eq_mem, decide_eq_false_iff_not]
      by_cases hx : c ∈ v.names "extensions"
      · exact .inl hx
      · exact .inr ⟨hmem, hx⟩
    · rw [List.isEmpty_iff.mp hE] at hmem
      cases hmem
  -- §2.5 critical supported
  · have := h4.criticalSupported
    simp only [criticalSupported, Json.names] at this ⊢
    rw [same "critical"]; exact this
  -- §4.1.5, §4.1.6
  · have := h4.createdAtPresent
    simp only [createdAtPresent, Json.has] at this ⊢
    rw [same "created_at"]; exact this
  · have := h4.createdAtType
    simp only [createdAtType, Json.strOrAbsent] at this ⊢
    rw [same "created_at"]; exact this
  · have := h4.updatedAtType
    simp only [updatedAtType, Json.strOrAbsent] at this ⊢
    rw [same "updated_at"]; exact this
  -- §4.1.8, §4.1.9
  · have := h4.linkExclusive
    simp only [link04Exclusive, linkExclusive, Json.has] at this ⊢
    rw [get?_migrate_redacted_from g1, get?_migrate_amended_from g2]; exact this
  · have := h4.redactedType
    simp only [redacted04Type, redactedFromType] at this ⊢
    rw [get?_migrate_redacted_from g1]; exact this
  · have := h4.redactedHash
    simp only [redacted04Hash, redactedFromHash] at this ⊢
    rw [get?_migrate_redacted_from g1]; exact this
  · have := h4.amendedUuid
    simp only [amended04Uuid, amendedFromUuid] at this ⊢
    rw [get?_migrate_amended_from g2]; exact this
  · have := h4.amendedHash
    simp only [amended04Hash, amendedFromHash] at this ⊢
    rw [get?_migrate_amended_from g2]; exact this
  · simp [noRedacted, Json.has, get?_migrate_redacted]
  · simp [noAmended, Json.has, get?_migrate_amended]
  · simp only [groupReserved, Json.has]
    rw [same "group"]
    simpa [Json.has] using d3
  -- §4.1.10 to §4.1.15 array types
  · simp only [arrayType, Json.objArrOrAbsent, get?_migrate_sessions, List.all_cons,
      Bool.and_eq_true, List.all_eq_true]
    refine ⟨rfl, fun s hs => ?_⟩
    obtain ⟨i, hi, rfl⟩ := List.mem_mapIdx.mp hs
    rfl
  · have := h4.partiesType
    simp only [arrayType, Json.objArrOrAbsent] at this ⊢
    rw [same "parties"]; exact this
  · simp only [arrayType, Json.objArrOrAbsent, get?_migrate_events, List.all_eq_true]
    intro e he
    exact isObj_of_hasStr (E e (by rw [events_migrate]; exact he)).type
  · simp only [arrayType, Json.objArrOrAbsent, get?_migrate_dialog, List.all_eq_true]
    intro d hd
    obtain ⟨d0, _, rfl⟩ := List.mem_map.mp hd
    exact isObj_migrateDialog d0
  · have := h4.analysisType
    simp only [arrayType, Json.objArrOrAbsent] at this ⊢
    rw [same "analysis"]; exact this
  · have := h4.attachmentsType
    simp only [arrayType, Json.objArrOrAbsent] at this ⊢
    rw [same "attachments"]; exact this
  -- §4.1.10 a Session exists
  · simp [sessionMust, sessions_migrate]
  -- §4.2 Session Objects
  · simp only [sessionParties, List.all_eq_true]
    rw [parties_migrate]
    intro s hs
    rcases mem_sessions_migrate hs with rfl | ⟨i, hi, rfl⟩
    · exact refOk_none (get?_sessionAll_other (by decide))
    · rw [refOk_some (get?_sessionFor_parties _ _)]
      exact idxOk_natsJ (refOk_lt (DP _ (List.getElem_mem hi)))
  · simp only [sessionOriginator, List.all_eq_true]
    rw [parties_migrate]
    intro s hs
    rcases mem_sessions_migrate hs with rfl | ⟨i, hi, rfl⟩
    · exact refOk_none (get?_sessionAll_other (by decide))
    · cases ho : one? (dialogs v)[i] "originator" with
      | none => exact refOk_none (by rw [get?_sessionFor_originator, ho]; rfl)
      | some o =>
        rw [refOk_some (j := natJ o) (by rw [get?_sessionFor_originator, ho]; rfl)]
        exact idxOk_natJ_one (one?_lt (DO _ (List.getElem_mem hi)) ho)
  · simp only [sessionRefsType, Json.objArrOrAbsent, List.all_eq_true]
    intro s hs
    rcases mem_sessions_migrate hs with rfl | ⟨i, hi, rfl⟩
    · rw [get?_sessionAll_other (by decide)]
    · rw [get?_sessionFor_sessions]
  · simp only [sessionDialog, List.all_eq_true]
    rw [length_dialogs_migrate]
    intro s hs
    rcases mem_sessions_migrate hs with rfl | ⟨i, hi, rfl⟩
    · rw [refOk_some (get?_sessionAll_dialog _)]
      exact idxOk_natsJ fun j hj => List.mem_range.mp hj
    · rw [refOk_some (get?_sessionFor_dialog _ _)]
      apply idxOk_natsJ
      unfold sessionDialogs
      split
      · exact refOk_lt (DR _ (List.getElem_mem hi))
      · split
        · intro j hj; cases hj
        · intro j hj
          rw [List.mem_singleton] at hj
          rw [hj]; exact hi
  · simp only [sessionRefSession, List.all_eq_true]
    intro s hs r hr
    rw [items_sessions_nil hs] at hr; cases hr
  · simp only [sessionRefType, List.all_eq_true]
    intro s hs r hr
    rw [items_sessions_nil hs] at hr; cases hr
  -- §4.3 Event Object index members
  · simp only [eventRef, List.all_eq_true, Bool.or_eq_true]
    exact fun e he => .inr (E e he).rSessions
  · simp only [eventRef, List.all_eq_true, Bool.or_eq_true]
    exact fun e he => .inr (E e he).rParty
  · simp only [eventRef, List.all_eq_true, Bool.or_eq_true]
    exact fun e he => .inr (refOk_none (E e he).noDialog)
  · simp only [eventRecording, List.all_eq_true, Bool.or_eq_true, bne_iff_ne]
    exact fun e he => .inl (E e he).notContributors
  · simp only [eventRef, List.all_eq_true, Bool.or_eq_true]
    exact fun e he => .inr (refOk_none (E e he).noContributors)
  · simp only [eventRef, List.all_eq_true, Bool.or_eq_true]
    exact fun e he => .inr (E e he).rTransferee
  · simp only [eventRef, List.all_eq_true, Bool.or_eq_true]
    exact fun e he => .inr (E e he).rTarget
  · simp only [eventRef, List.all_eq_true, Bool.or_eq_true]
    exact fun e he => .inr (E e he).rConsultation
  · simp only [eventRef, List.all_eq_true, Bool.or_eq_true]
    exact fun e he => .inr (E e he).rTargetSession
  -- §4.5 Dialog Objects
  · apply all_dialogs_migrate
    intro d hd
    cases hg : gone d with
    | true => rw [migrateDialog_gone hg]; rfl
    | false =>
      simp only [Bool.or_eq_true]
      right
      simp only [Json.has, type_migrateDialog hg]
      exact has_of_hasStr (DT d hd)
  · apply all_dialogs_migrate
    intro d hd
    cases hg : gone d with
    | true => rw [migrateDialog_gone hg]; rfl
    | false =>
      simp only [Json.strOrAbsent, type_migrateDialog hg]
      exact strOrAbsent_of_hasStr (DT d hd)
  · apply all_dialogs_migrate
    intro d hd
    cases hg : gone d with
    | true => rw [migrateDialog_gone hg]; rfl
    | false =>
      have hg' := hg
      simp only [gone, Bool.or_eq_false_iff] at hg'
      have ht : (migrateDialog d).strIs "type" "transfer" = false := by
        have := hg'.1
        simp only [Json.strIs] at this ⊢
        rw [type_migrateDialog hg]; exact this
      simp [removedTransferMembers, ht,
        has_migrateDialog_removed d (k := "transferee") (by decide),
        has_migrateDialog_removed d (k := "transferor") (by decide),
        has_migrateDialog_removed d (k := "transfer_target") (by decide),
        has_migrateDialog_removed d (k := "original") (by decide),
        has_migrateDialog_removed d (k := "consultation") (by decide),
        has_migrateDialog_removed d (k := "target_dialog") (by decide)]
  · apply all_dialogs_migrate
    intro d hd
    cases hg : gone d with
    | true => rw [migrateDialog_gone hg]; rfl
    | false =>
      have hg' := hg
      simp only [gone, Bool.or_eq_false_iff] at hg'
      have ht : (migrateDialog d).strIs "type" "recording-set" = false := by
        have := hg'.2
        simp only [Json.strIs] at this ⊢
        rw [type_migrateDialog hg]; exact this
      simp [ht, has_migrateDialog_removed d (k := "recordings") (by decide),
        has_migrateDialog_removed d (k := "recording_set") (by decide)]
  · apply all_dialogs_migrate
    intro d _
    simp [has_migrateDialog_removed d (k := "party_history") (by decide)]
  · apply all_dialogs_migrate
    intro d _
    simp [has_migrateDialog_removed d (k := "originator") (by decide)]
  · simp only [dialogParties]
    rw [parties_migrate]
    apply all_dialogs_migrate
    intro d hd
    exact migrateDialog_parties (DP d hd) (DO d hd)
  · apply all_dialogs_migrate
    intro d hd
    cases hg : gone d with
    | true => rw [migrateDialog_gone hg]; rfl
    | false =>
      have X := h4.dialogIncompleteX
      simp only [dialog04IncompleteX, List.all_eq_true, Bool.or_eq_true, Bool.not_eq_true',
        incomplete04Forbidden, List.all_cons, List.all_nil, Bool.and_true,
        Bool.and_eq_true] at X
      have hs : (migrateDialog d).strIs "type" "incomplete" = d.strIs "type" "incomplete" := by
        simp only [Json.strIs, type_migrateDialog hg]
      rw [hs]
      rcases X d hd with h | ⟨x1, x2, x3, x4, x5, x6, x7⟩
      · simp [h]
      · simp only [Bool.or_eq_true, Bool.not_eq_true']
        right
        simp only [incompleteForbidden, List.all_cons, List.all_nil, Bool.and_true,
          Bool.and_eq_true, Bool.not_eq_true',
          has_migrateDialog_other hg (k := "mediatype") (by decide) (by decide),
          has_migrateDialog_other hg (k := "filename") (by decide) (by decide),
          has_migrateDialog_other hg (k := "body") (by decide) (by decide),
          has_migrateDialog_other hg (k := "encoding") (by decide) (by decide),
          has_migrateDialog_other hg (k := "url") (by decide) (by decide),
          has_migrateDialog_other hg (k := "content_hash") (by decide) (by decide),
          has_migrateDialog_other hg (k := "message_id") (by decide) (by decide),
          has_migrateDialog_other hg (k := "redacted_segments") (by decide) (by decide)]
        exact ⟨x1, x2, x3, x4, x5, x6, x7, d4 d hd⟩
  · apply all_dialogs_migrate
    intro d hd
    cases hg : gone d with
    | true => rw [migrateDialog_gone hg]; rfl
    | false =>
      have X := h4.dialogDisposition
      simp only [dialogDisposition, List.all_eq_true] at X
      have hs : (migrateDialog d).strIs "type" "incomplete" = d.strIs "type" "incomplete" := by
        simp only [Json.strIs, type_migrateDialog hg]
      rw [hs, has_migrateDialog_other hg (k := "disposition") (by decide) (by decide)]
      exact X d hd
  -- §4.6 Attachment Objects
  · unfold attachmentParty; rw [attachments_migrate]; exact h4.attachmentParty
  · unfold attachmentPartyRange; rw [attachments_migrate, parties_migrate]
    exact h4.attachmentPartyRange
  · unfold attachmentEither; rw [attachments_migrate]
    have := h4.attachmentHasDialog
    simp only [attachment04Dialog, List.all_eq_true] at this
    simp only [List.all_eq_true, Bool.or_eq_true]
    exact fun a ha => .inl (this a ha)
  · unfold attachmentDialog; rw [attachments_migrate, length_dialogs_migrate]
    exact h4.attachmentDialog
  · unfold attachmentSession; rw [attachments_migrate]
    simp only [List.all_eq_true]
    exact fun a ha => refOk_none (get?_none_of_has (d5 a ha))
  -- §4.7 Analysis Objects
  · unfold analysisDialog; rw [analyses_migrate, length_dialogs_migrate]
    exact h4.analysisDialog
  · unfold analysisSessions; rw [analyses_migrate]
    simp only [List.all_eq_true]
    exact fun a ha => refOk_none (get?_none_of_has (d6 a ha).1)
  · unfold analysisAttachment; rw [analyses_migrate, attachments_migrate]
    exact h4.analysisAttachment
  · unfold analysisAnalysis; rw [analyses_migrate]
    simp only [List.all_eq_true]
    exact fun a ha => refOk_none (get?_none_of_has (d6 a ha).2)
  · unfold analysisNoSelf; rw [analyses_migrate]
    exact noSelfFrom_of_absent (fun a ha => get?_none_of_has (d6 a ha).2) 0
  · unfold analysisVendor; rw [analyses_migrate]; exact h4.analysisVendor

/-- **The migration theorem.** A 0.4.0 unsigned vCon that keeps the 0.4.0
rules and is in the domain of the migration becomes a valid 0.5.0 vCon. -/
theorem migrate_valid {supported : List String} {v : Json}
    (h4 : valid04 supported v = true) (hm : migratable v = true) :
    valid05 supported (migrate v) = true :=
  (valid05_iff_holds supported (migrate v)).mpr
    (migrate_holds ((valid04_iff supported v).mp h4) hm)

/-! ## Outside the domain -/

/-- A 0.4.0 vCon that -04 allows: its `transfer` Dialog Object has no
`start`, which Table 1 of -04 marks optional for that type. -/
def transferWithoutStart : Json :=
  .obj [("vcon", .str "0.4.0"), ("uuid", .str "018e3f72-c3a8-8b8e-b468-6dbb19d3e9d1"),
    ("created_at", .str "2026-10-23T00:00:00Z"),
    ("parties", .arr [.obj [], .obj [], .obj []]),
    ("dialog", .arr [
      .obj [("type", .str "recording"), ("parties", .arr [.num 0, .num 1])],
      .obj [("type", .str "recording"), ("parties", .arr [.num 1, .num 2])],
      .obj [("type", .str "transfer"), ("transferee", .num 0), ("transferor", .num 1),
        ("transfer_target", .num 2), ("original", .num 0), ("target_dialog", .num 1)]])]

/-- **Finding.** Appendix A.1 does not always yield a valid 0.5.0 vCon. This
0.4.0 vCon keeps the 0.4.0 rules, and its migration breaks §4.3.2 ("The time
parameter MUST be provided"): the only time a `transfer` Dialog Object has is
its `start`, which -04 does not require. The same holds for a `transfer`
Dialog Object without `transferor`, `transferee` or `original`, which -04
asks for with a SHOULD and -05 requires of every transfer Event Object. -/
theorem migrate_needs_transfer_start :
    valid04 [] transferWithoutStart = true ∧
    migratable transferWithoutStart = false ∧
    valid05 [] (migrate transferWithoutStart) = false ∧
    violations [] (migrate transferWithoutStart) = ["4.3.2-time"] := by
  decide

end VconCore05
