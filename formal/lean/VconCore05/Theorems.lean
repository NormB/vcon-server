/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import VconCore05.Rules

/-!
# What is proved of `valid05`

* `valid05_iff_holds`: `valid05` is exactly the conjunction of the per-rule
  predicates (soundness and its converse).
* `violations_nil_iff`, `firstViolation_none_iff`: the oracle's verdict and
  its first violated rule agree with `valid05`.
* `Refs`, `valid05_no_dangling`: a valid vCon has no dangling index.
* `valid05_session_exists`, `valid05_attachment_anchored`,
  `valid05_no_self_analysis`, `valid05_contributors_recording`: the
  cross-rules, in the words of the draft.
* `valid05_congr`, `valid05_set_unknown`, `valid05_erase_unknown`: a member
  the model does not read is ignored.
* `valid05_mono_supported`: a reader that supports more extensions accepts at
  least as much.
-/

namespace VconCore05

/-- Every per-rule predicate, as one proposition: a field for the form and one
for each rule of `rules`, named by the rule id. -/
structure Holds (supported : List String) (v : Json) : Prop where
  /-- §6.4: the body is in the unsigned form and in no other. -/
  form : classify v = .one .unsigned
  /-- Rule `4.1.1-present`. -/
  r_4_1_1_present : vconPresent v = true
  /-- Rule `4.1.1-value`. -/
  r_4_1_1_value : vconValue v = true
  /-- Rule `4.1.2-present`. -/
  r_4_1_2_present : uuidPresent v = true
  /-- Rule `4.1.2-type`. -/
  r_4_1_2_type : uuidType v = true
  /-- Rule `4.1.3-type`. -/
  r_4_1_3_type : extensionsType v = true
  /-- Rule `4.1.4-type`. -/
  r_4_1_4_type : criticalType v = true
  /-- Rule `4.1.3-critical-subset`. -/
  r_4_1_3_critical_subset : criticalSubset v = true
  /-- Rule `2.5-critical-refuse`. -/
  r_2_5_critical_refuse : criticalSupported supported v = true
  /-- Rule `4.1.5-present`. -/
  r_4_1_5_present : createdAtPresent v = true
  /-- Rule `4.1.5-type`. -/
  r_4_1_5_type : createdAtType v = true
  /-- Rule `4.1.6-type`. -/
  r_4_1_6_type : updatedAtType v = true
  /-- Rule `4.1.8-exclusive`. -/
  r_4_1_8_exclusive : linkExclusive v = true
  /-- Rule `4.1.8-from-type`. -/
  r_4_1_8_from_type : redactedFromType v = true
  /-- Rule `4.1.8-from-hash`. -/
  r_4_1_8_from_hash : redactedFromHash v = true
  /-- Rule `4.1.9-from-uuid`. -/
  r_4_1_9_from_uuid : amendedFromUuid v = true
  /-- Rule `4.1.9-from-hash`. -/
  r_4_1_9_from_hash : amendedFromHash v = true
  /-- Rule `4.1.8-renamed`. -/
  r_4_1_8_renamed : noRedacted v = true
  /-- Rule `4.1.9-renamed`. -/
  r_4_1_9_renamed : noAmended v = true
  /-- Rule `7.3.2-group-reserved`. -/
  r_7_3_2_group_reserved : groupReserved v = true
  /-- Rule `4.1.10-type`. -/
  r_4_1_10_type : arrayType "sessions" v = true
  /-- Rule `4.1.11-type`. -/
  r_4_1_11_type : arrayType "parties" v = true
  /-- Rule `4.1.12-type`. -/
  r_4_1_12_type : arrayType "events" v = true
  /-- Rule `4.1.13-type`. -/
  r_4_1_13_type : arrayType "dialog" v = true
  /-- Rule `4.1.14-type`. -/
  r_4_1_14_type : arrayType "analysis" v = true
  /-- Rule `4.1.15-type`. -/
  r_4_1_15_type : arrayType "attachments" v = true
  /-- Rule `4.1.10-session-must`. -/
  r_4_1_10_session_must : sessionMust v = true
  /-- Rule `4.2.3-range`. -/
  r_4_2_3_range : sessionParties v = true
  /-- Rule `4.2.4-range`. -/
  r_4_2_4_range : sessionOriginator v = true
  /-- Rule `4.2.6-type`. -/
  r_4_2_6_type : sessionRefsType v = true
  /-- Rule `4.2.7-range`. -/
  r_4_2_7_range : sessionDialog v = true
  /-- Rule `4.2.8-session`. -/
  r_4_2_8_session : sessionRefSession v = true
  /-- Rule `4.2.8-type`. -/
  r_4_2_8_type : sessionRefType v = true
  /-- Rule `4.3.1-type`. -/
  r_4_3_1_type : eventType v = true
  /-- Rule `4.3.2-time`. -/
  r_4_3_2_time : eventTime v = true
  /-- Rule `4.3.3-present`. -/
  r_4_3_3_present : eventCells "sessions" v = true
  /-- Rule `4.3.3-single`. -/
  r_4_3_3_single : eventSessionsSingle v = true
  /-- Rule `4.3.3-range`. -/
  r_4_3_3_range : (eventRef .either "sessions" fun v => (sessions v).length) v = true
  /-- Rule `4.3.4-party`. -/
  r_4_3_4_party : eventCells "party" v = true
  /-- Rule `4.3.4-range`. -/
  r_4_3_4_range : (eventRef .one "party" fun v => (parties v).length) v = true
  /-- Rule `4.3.5-dialog`. -/
  r_4_3_5_dialog : eventCells "dialog" v = true
  /-- Rule `4.3.5-range`. -/
  r_4_3_5_range : (eventRef .one "dialog" fun v => (dialogs v).length) v = true
  /-- Rule `4.3.5-recording`. -/
  r_4_3_5_recording : eventRecording v = true
  /-- Rule `4.3.6-present`. -/
  r_4_3_6_present : eventCells "channel" v = true
  /-- Rule `4.3.7-contributors`. -/
  r_4_3_7_contributors : eventCells "contributors" v = true
  /-- Rule `4.3.7-range`. -/
  r_4_3_7_range : (eventRef .nullable "contributors" fun v => (parties v).length) v = true
  /-- Rule `4.3.8-button`. -/
  r_4_3_8_button : eventCells "button" v = true
  /-- Rule `4.3.9-transferee`. -/
  r_4_3_9_transferee : eventCells "transferee" v = true
  /-- Rule `4.3.9-range`. -/
  r_4_3_9_range : (eventRef .one "transferee" fun v => (parties v).length) v = true
  /-- Rule `4.3.10-target`. -/
  r_4_3_10_target : eventCells "transfer_target" v = true
  /-- Rule `4.3.10-range`. -/
  r_4_3_10_range : (eventRef .one "transfer_target" fun v => (parties v).length) v = true
  /-- Rule `4.3.11-consultation`. -/
  r_4_3_11_consultation : eventCells "consultation" v = true
  /-- Rule `4.3.11-range`. -/
  r_4_3_11_range : (eventRef .one "consultation" fun v => (sessions v).length) v = true
  /-- Rule `4.3.12-target-session`. -/
  r_4_3_12_target_session : eventCells "target_session" v = true
  /-- Rule `4.3.12-range`. -/
  r_4_3_12_range : (eventRef .one "target_session" fun v => (sessions v).length) v = true
  /-- Rule `4.5.1-empty`. -/
  r_4_5_1_empty : dialogTypePresent v = true
  /-- Rule `4.5.1-type`. -/
  r_4_5_1_type : dialogTypeString v = true
  /-- Rule `4.5-removed-transfer`. -/
  r_4_5_removed_transfer : noTransferDialog v = true
  /-- Rule `4.5-removed-set`. -/
  r_4_5_removed_set : noRecordingSet v = true
  /-- Rule `4.5-removed-history`. -/
  r_4_5_removed_history : noPartyHistory v = true
  /-- Rule `4.5-removed-originator`. -/
  r_4_5_removed_originator : noDialogOriginator v = true
  /-- Rule `4.5.4-range`. -/
  r_4_5_4_range : dialogParties v = true
  /-- Rule `4.5.1-table5-x`. -/
  r_4_5_1_table5_x : dialogIncompleteX v = true
  /-- Rule `4.5.8-must`. -/
  r_4_5_8_must : dialogDisposition v = true
  /-- Rule `4.6.3-party`. -/
  r_4_6_3_party : attachmentParty v = true
  /-- Rule `4.6.3-range`. -/
  r_4_6_3_range : attachmentPartyRange v = true
  /-- Rule `4.6.4-either`. -/
  r_4_6_4_either : attachmentEither v = true
  /-- Rule `4.6.4-range`. -/
  r_4_6_4_range : attachmentDialog v = true
  /-- Rule `4.6.5-range`. -/
  r_4_6_5_range : attachmentSession v = true
  /-- Rule `4.7.2-range`. -/
  r_4_7_2_range : analysisDialog v = true
  /-- Rule `4.7.3-range`. -/
  r_4_7_3_range : analysisSessions v = true
  /-- Rule `4.7.4-range`. -/
  r_4_7_4_range : analysisAttachment v = true
  /-- Rule `4.7.5-range`. -/
  r_4_7_5_range : analysisAnalysis v = true
  /-- Rule `4.7.5-no-self`. -/
  r_4_7_5_no_self : analysisNoSelf v = true
  /-- Rule `4.7.8-vendor`. -/
  r_4_7_8_vendor : analysisVendor v = true

/-- Soundness and completeness of the conjunction: `valid05` holds exactly
when the body is unsigned and every per-rule predicate holds. -/
theorem valid05_iff_holds (supported : List String) (v : Json) :
    valid05 supported v = true ↔ Holds supported v := by
  constructor
  · intro h
    simp only [valid05, rules, List.all_cons, List.all_nil, Bool.and_true, Bool.and_eq_true,
      beq_iff_eq] at h
    obtain ⟨h0, h1, h2, h3, h4, h5, h6, h7, h8, h9, h10, h11, h12, h13, h14, h15, h16, h17, h18, h19, h20, h21, h22, h23, h24, h25, h26, h27, h28, h29, h30, h31, h32, h33, h34, h35, h36, h37, h38, h39, h40, h41, h42, h43, h44, h45, h46, h47, h48, h49, h50, h51, h52, h53, h54, h55, h56, h57, h58, h59, h60, h61, h62, h63, h64, h65, h66, h67, h68, h69, h70, h71, h72, h73, h74⟩ := h
    exact ⟨h0, h1, h2, h3, h4, h5, h6, h7, h8, h9, h10, h11, h12, h13, h14, h15, h16, h17, h18, h19, h20, h21, h22, h23, h24, h25, h26, h27, h28, h29, h30, h31, h32, h33, h34, h35, h36, h37, h38, h39, h40, h41, h42, h43, h44, h45, h46, h47, h48, h49, h50, h51, h52, h53, h54, h55, h56, h57, h58, h59, h60, h61, h62, h63, h64, h65, h66, h67, h68, h69, h70, h71, h72, h73, h74⟩
  · intro h
    simp only [valid05, rules, List.all_cons, List.all_nil, Bool.and_true, Bool.and_eq_true,
      beq_iff_eq]
    exact ⟨h.form, h.r_4_1_1_present, h.r_4_1_1_value, h.r_4_1_2_present, h.r_4_1_2_type, h.r_4_1_3_type, h.r_4_1_4_type, h.r_4_1_3_critical_subset, h.r_2_5_critical_refuse, h.r_4_1_5_present, h.r_4_1_5_type, h.r_4_1_6_type, h.r_4_1_8_exclusive, h.r_4_1_8_from_type, h.r_4_1_8_from_hash, h.r_4_1_9_from_uuid, h.r_4_1_9_from_hash, h.r_4_1_8_renamed, h.r_4_1_9_renamed, h.r_7_3_2_group_reserved, h.r_4_1_10_type, h.r_4_1_11_type, h.r_4_1_12_type, h.r_4_1_13_type, h.r_4_1_14_type, h.r_4_1_15_type, h.r_4_1_10_session_must, h.r_4_2_3_range, h.r_4_2_4_range, h.r_4_2_6_type, h.r_4_2_7_range, h.r_4_2_8_session, h.r_4_2_8_type, h.r_4_3_1_type, h.r_4_3_2_time, h.r_4_3_3_present, h.r_4_3_3_single, h.r_4_3_3_range, h.r_4_3_4_party, h.r_4_3_4_range, h.r_4_3_5_dialog, h.r_4_3_5_range, h.r_4_3_5_recording, h.r_4_3_6_present, h.r_4_3_7_contributors, h.r_4_3_7_range, h.r_4_3_8_button, h.r_4_3_9_transferee, h.r_4_3_9_range, h.r_4_3_10_target, h.r_4_3_10_range, h.r_4_3_11_consultation, h.r_4_3_11_range, h.r_4_3_12_target_session, h.r_4_3_12_range, h.r_4_5_1_empty, h.r_4_5_1_type, h.r_4_5_removed_transfer, h.r_4_5_removed_set, h.r_4_5_removed_history, h.r_4_5_removed_originator, h.r_4_5_4_range, h.r_4_5_1_table5_x, h.r_4_5_8_must, h.r_4_6_3_party, h.r_4_6_3_range, h.r_4_6_4_either, h.r_4_6_4_range, h.r_4_6_5_range, h.r_4_7_2_range, h.r_4_7_3_range, h.r_4_7_4_range, h.r_4_7_5_range, h.r_4_7_5_no_self, h.r_4_7_8_vendor⟩

/-- `valid05` implies every rule of the list, and the converse. -/
theorem valid05_iff_rules (supported : List String) (v : Json) :
    valid05 supported v = true ↔
      classify v = .one .unsigned ∧ ∀ r ∈ rules, r.check supported v = true := by
  simp [valid05, List.all_eq_true]

/-- The oracle reports no violated rule exactly when every rule holds. -/
theorem violations_nil_iff (supported : List String) (v : Json) :
    violations supported v = [] ↔ ∀ r ∈ rules, r.check supported v = true := by
  simp [violations, List.filter_eq_nil_iff]

/-- The oracle names a first violated rule exactly when some rule fails. -/
theorem firstViolation_none_iff (supported : List String) (v : Json) :
    firstViolation supported v = none ↔ ∀ r ∈ rules, r.check supported v = true := by
  simp [firstViolation, List.find?_eq_none]

theorem find?_map_eq_filter_map_head? {α β : Type} (p : α → Bool) (f : α → β) (l : List α) :
    (l.find? p).map f = ((l.filter p).map f).head? := by
  simp

/-- The first violated rule is the head of the list of violated rules. -/
theorem firstViolation_eq_head (supported : List String) (v : Json) :
    firstViolation supported v = (violations supported v).head? :=
  find?_map_eq_filter_map_head? _ _ _

/-- A body in the unsigned form is valid exactly when the oracle reports no
violated rule. -/
theorem valid05_iff_no_violation (supported : List String) (v : Json) :
    valid05 supported v = true ↔
      classify v = .one .unsigned ∧ violations supported v = [] := by
  rw [valid05_iff_rules, violations_nil_iff]

/-! ## No dangling reference -/

/-- A reference that `refOk` accepts is below the bound. -/
theorem refOk_lt {sh : Shape} {n : Nat} {o : Json} {k : String}
    (h : refOk sh n o k = true) : ∀ i ∈ refs sh o k, i < n := by
  unfold refOk at h
  unfold refs
  cases hg : o.get? k with
  | none => simp
  | some j =>
    simp only [hg] at h ⊢
    cases hi : idx? sh j with
    | none => simp [hi] at h
    | some is =>
      simp only [hi, List.all_eq_true, decide_eq_true_eq] at h
      simpa [hi] using h

/-- An index below the length of an array resolves to an element of it. -/
theorem resolves {α : Type} {xs : List α} {i : Nat} (h : i < xs.length) :
    ∃ x, xs[i]? = some x :=
  ⟨xs[i], List.getElem?_eq_getElem h⟩

/-- Every index member the model reads, with the array it points into. -/
structure Refs (v : Json) : Prop where
  /-- §4.2.3 -/
  session_parties : ∀ s ∈ sessions v, ∀ i ∈ refs .many s "parties", i < (parties v).length
  /-- §4.2.4 -/
  session_originator : ∀ s ∈ sessions v, ∀ i ∈ refs .one s "originator", i < (parties v).length
  /-- §4.2.7 -/
  session_dialog : ∀ s ∈ sessions v, ∀ i ∈ refs .many s "dialog", i < (dialogs v).length
  /-- §4.2.8 (Session_Reference `session`) -/
  session_reference : ∀ s ∈ sessions v, ∀ r ∈ s.items "sessions",
    ∀ i ∈ refs .one r "session", i < (sessions v).length
  /-- §4.3.3 -/
  event_sessions : ∀ e ∈ events v, isCore e = true →
    ∀ i ∈ refs .either e "sessions", i < (sessions v).length
  /-- §4.3.4 -/
  event_party : ∀ e ∈ events v, isCore e = true →
    ∀ i ∈ refs .one e "party", i < (parties v).length
  /-- §4.3.5 -/
  event_dialog : ∀ e ∈ events v, isCore e = true →
    ∀ i ∈ refs .one e "dialog", i < (dialogs v).length
  /-- §4.3.7 -/
  event_contributors : ∀ e ∈ events v, isCore e = true →
    ∀ i ∈ refs .nullable e "contributors", i < (parties v).length
  /-- §4.3.9 -/
  event_transferee : ∀ e ∈ events v, isCore e = true →
    ∀ i ∈ refs .one e "transferee", i < (parties v).length
  /-- §4.3.10 -/
  event_transfer_target : ∀ e ∈ events v, isCore e = true →
    ∀ i ∈ refs .one e "transfer_target", i < (parties v).length
  /-- §4.3.11 -/
  event_consultation : ∀ e ∈ events v, isCore e = true →
    ∀ i ∈ refs .one e "consultation", i < (sessions v).length
  /-- §4.3.12 -/
  event_target_session : ∀ e ∈ events v, isCore e = true →
    ∀ i ∈ refs .one e "target_session", i < (sessions v).length
  /-- §4.5.4 -/
  dialog_parties : ∀ d ∈ dialogs v, ∀ i ∈ refs .channels d "parties", i < (parties v).length
  /-- §4.6.3 -/
  attachment_party : ∀ a ∈ attachments v, ∀ i ∈ refs .one a "party", i < (parties v).length
  /-- §4.6.4 -/
  attachment_dialog : ∀ a ∈ attachments v, ∀ i ∈ refs .one a "dialog", i < (dialogs v).length
  /-- §4.6.5 -/
  attachment_session : ∀ a ∈ attachments v,
    ∀ i ∈ refs .either a "session", i < (sessions v).length
  /-- §4.7.2 -/
  analysis_dialog : ∀ a ∈ analyses v, ∀ i ∈ refs .either a "dialog", i < (dialogs v).length
  /-- §4.7.3 -/
  analysis_sessions : ∀ a ∈ analyses v,
    ∀ i ∈ refs .either a "sessions", i < (sessions v).length
  /-- §4.7.4 -/
  analysis_attachment : ∀ a ∈ analyses v,
    ∀ i ∈ refs .either a "attachment", i < (attachments v).length
  /-- §4.7.5 -/
  analysis_analysis : ∀ a ∈ analyses v,
    ∀ i ∈ refs .either a "analysis", i < (analyses v).length

theorem eventRef_lt {sh : Shape} {param : String} {n : Json → Nat} {v : Json}
    (h : eventRef sh param n v = true) :
    ∀ e ∈ events v, isCore e = true → ∀ i ∈ refs sh e param, i < n v := by
  intro e he hc
  simp only [eventRef, List.all_eq_true, Bool.or_eq_true, Bool.not_eq_true'] at h
  rcases h e he with h | h
  · rw [hc] at h; cases h
  · exact refOk_lt h

/-- A valid vCon has no dangling reference: every index member the model
reads has the type the draft gives it and points at an element that
exists. -/
theorem valid05_no_dangling {supported : List String} {v : Json}
    (h : valid05 supported v = true) : Refs v := by
  have H := (valid05_iff_holds supported v).mp h
  refine
    { session_parties := ?_, session_originator := ?_, session_dialog := ?_,
      session_reference := ?_,
      event_sessions := eventRef_lt H.r_4_3_3_range,
      event_party := eventRef_lt H.r_4_3_4_range,
      event_dialog := eventRef_lt H.r_4_3_5_range,
      event_contributors := eventRef_lt H.r_4_3_7_range,
      event_transferee := eventRef_lt H.r_4_3_9_range,
      event_transfer_target := eventRef_lt H.r_4_3_10_range,
      event_consultation := eventRef_lt H.r_4_3_11_range,
      event_target_session := eventRef_lt H.r_4_3_12_range,
      dialog_parties := ?_, attachment_party := ?_, attachment_dialog := ?_,
      attachment_session := ?_, analysis_dialog := ?_, analysis_sessions := ?_,
      analysis_attachment := ?_, analysis_analysis := ?_ }
  · have := H.r_4_2_3_range
    simp only [sessionParties, List.all_eq_true] at this
    exact fun s hs => refOk_lt (this s hs)
  · have := H.r_4_2_4_range
    simp only [sessionOriginator, List.all_eq_true] at this
    exact fun s hs => refOk_lt (this s hs)
  · have := H.r_4_2_7_range
    simp only [sessionDialog, List.all_eq_true] at this
    exact fun s hs => refOk_lt (this s hs)
  · have := H.r_4_2_8_session
    simp only [sessionRefSession, List.all_eq_true, Bool.and_eq_true] at this
    exact fun s hs r hr => refOk_lt (this s hs r hr).2
  · have := H.r_4_5_4_range
    simp only [dialogParties, List.all_eq_true] at this
    exact fun d hd => refOk_lt (this d hd)
  · have := H.r_4_6_3_range
    simp only [attachmentPartyRange, List.all_eq_true] at this
    exact fun a ha => refOk_lt (this a ha)
  · have := H.r_4_6_4_range
    simp only [attachmentDialog, List.all_eq_true] at this
    exact fun a ha => refOk_lt (this a ha)
  · have := H.r_4_6_5_range
    simp only [attachmentSession, List.all_eq_true] at this
    exact fun a ha => refOk_lt (this a ha)
  · have := H.r_4_7_2_range
    simp only [analysisDialog, List.all_eq_true] at this
    exact fun a ha => refOk_lt (this a ha)
  · have := H.r_4_7_3_range
    simp only [analysisSessions, List.all_eq_true] at this
    exact fun a ha => refOk_lt (this a ha)
  · have := H.r_4_7_4_range
    simp only [analysisAttachment, List.all_eq_true] at this
    exact fun a ha => refOk_lt (this a ha)
  · have := H.r_4_7_5_range
    simp only [analysisAnalysis, List.all_eq_true] at this
    exact fun a ha => refOk_lt (this a ha)

/-! ## The cross-rules, as the draft words them -/

/-- §4.1.10: "At least one Session Object MUST exist if the Events array or
the Dialog array contain objects." -/
theorem valid05_session_exists {supported : List String} {v : Json}
    (h : valid05 supported v = true) (hne : dialogs v ≠ [] ∨ events v ≠ []) :
    sessions v ≠ [] := by
  have := ((valid05_iff_holds supported v).mp h).r_4_1_10_session_must
  simp only [sessionMust, Bool.or_eq_true, Bool.and_eq_true, List.isEmpty_iff,
    Bool.not_eq_true', List.isEmpty_eq_false_iff] at this
  rcases this with ⟨hd, he⟩ | hs
  · rcases hne with h1 | h1
    · exact absurd hd h1
    · exact absurd he h1
  · exact hs

/-- §4.6.3, §4.6.4: every Attachment Object names its party, which exists,
and a Dialog Object or a Session Object, each of which exists. -/
theorem valid05_attachment_anchored {supported : List String} {v : Json}
    (h : valid05 supported v = true) :
    ∀ a ∈ attachments v,
      a.has "party" = true ∧ (a.has "dialog" = true ∨ a.has "session" = true) ∧
      (∀ i ∈ refs .one a "party", ∃ p, (parties v)[i]? = some p) ∧
      (∀ i ∈ refs .one a "dialog", ∃ d, (dialogs v)[i]? = some d) ∧
      (∀ i ∈ refs .either a "session", ∃ s, (sessions v)[i]? = some s) := by
  intro a ha
  have H := (valid05_iff_holds supported v).mp h
  have R := valid05_no_dangling h
  have h1 := H.r_4_6_3_party
  have h2 := H.r_4_6_4_either
  simp only [attachmentParty, List.all_eq_true] at h1
  simp only [attachmentEither, List.all_eq_true, Bool.or_eq_true] at h2
  exact ⟨h1 a ha, h2 a ha, fun i hi => resolves (R.attachment_party a ha i hi),
    fun i hi => resolves (R.attachment_dialog a ha i hi),
    fun i hi => resolves (R.attachment_session a ha i hi)⟩

theorem noSelfFrom_spec {as : List Json} {n : Nat} (h : noSelfFrom n as = true) :
    ∀ i a, as[i]? = some a → n + i ∉ refs .either a "analysis" := by
  induction as generalizing n with
  | nil => intro i a hi; simp at hi
  | cons x r ih =>
    simp only [noSelfFrom, Bool.and_eq_true, Bool.not_eq_true'] at h
    intro i a hi
    cases i with
    | zero =>
      simp only [List.getElem?_cons_zero, Option.some.injEq] at hi
      subst hi
      simpa using h.1
    | succ i =>
      simp only [List.getElem?_cons_succ] at hi
      have := ih h.2 i a hi
      rwa [Nat.add_assoc, Nat.add_comm 1 i] at this

/-- §4.7.5: "An Analysis Object MUST NOT reference itself in the analysis
parameter." -/
theorem valid05_no_self_analysis {supported : List String} {v : Json}
    (h : valid05 supported v = true) :
    ∀ i a, (analyses v)[i]? = some a → i ∉ refs .either a "analysis" := by
  have := ((valid05_iff_holds supported v).mp h).r_4_7_5_no_self
  intro i a hi
  simpa using noSelfFrom_spec this i a hi

/-- §4.3.5: the Dialog Object a `channel-contributors` Event Object refers to
exists and is of type `recording`. -/
theorem valid05_contributors_recording {supported : List String} {v : Json}
    (h : valid05 supported v = true) :
    ∀ e ∈ events v, kindOf e = .channelContributors →
      ∀ i ∈ refs .one e "dialog", ∃ d, (dialogs v)[i]? = some d ∧
        d.strIs "type" "recording" = true := by
  intro e he hk i hi
  have H := (valid05_iff_holds supported v).mp h
  have hc : isCore e = true := by simp [isCore, hk]
  obtain ⟨d, hd⟩ := resolves ((valid05_no_dangling h).event_dialog e he hc i hi)
  have := H.r_4_3_5_recording
  simp only [eventRecording, List.all_eq_true, Bool.or_eq_true, bne_iff_ne, ne_eq] at this
  rcases this e he with h1 | h1
  · exact absurd hk h1
  · have := h1 i hi
    rw [hd] at this
    exact ⟨d, hd, this⟩

/-! ## Members the model does not read -/

/-- The top-level names the model reads: the markers of §6.4 and the members
of §4.1 that a rule mentions, with the names 0.5.0 removed or reserves. -/
def knownTop : List String :=
  ["parties", "dialog", "analysis", "attachments", "sessions", "events",
   "payload", "signatures", "ciphertext", "recipients",
   "vcon", "uuid", "extensions", "critical", "created_at", "updated_at",
   "redacted_from", "amended_from", "redacted", "amended", "group"]

/-- Two bodies that agree on every name of `knownTop` get the same verdict:
the model reads nothing else of the top-level object. -/
theorem valid05_congr {supported : List String} {v w : Json}
    (h : ∀ k ∈ knownTop, v.get? k = w.get? k) :
    valid05 supported v = valid05 supported w := by
  simp only [knownTop, List.mem_cons, List.not_mem_nil, or_false, forall_eq_or_imp,
    forall_eq] at h
  obtain ⟨h1, h2, h3, h4, h5, h6, h7, h8, h9, h10, h11, h12, h13, h14, h15, h16, h17, h18,
    h19, h20, h21⟩ := h
  simp only [valid05, classify, marked, unsignedMarkers, rules, List.all_cons, List.all_nil,
    List.any_cons, List.any_nil,
    vconPresent, vconValue, uuidPresent, uuidType, extensionsType, criticalType,
    criticalSubset, criticalSupported, createdAtPresent, createdAtType, updatedAtType,
    linkExclusive, redactedFromType, redactedFromHash, amendedFromUuid, amendedFromHash,
    noRedacted, noAmended, groupReserved, arrayType, sessionMust, sessionParties,
    sessionOriginator, sessionDialog, sessionRefsType, sessionRefSession, sessionRefType,
    eventType, eventTime, eventCells, eventSessionsSingle, eventRef, eventRecording,
    dialogTypePresent, dialogTypeString, noTransferDialog, noRecordingSet, noPartyHistory,
    noDialogOriginator, dialogParties, dialogIncompleteX, dialogDisposition,
    attachmentParty, attachmentPartyRange, attachmentEither, attachmentDialog,
    attachmentSession, analysisDialog, analysisSessions, analysisAttachment,
    analysisAnalysis, analysisNoSelf, analysisVendor,
    parties, dialogs, sessions, events, attachments, analyses,
    Json.has, Json.items, Json.names, Json.strIs, Json.strOrAbsent, Json.strArrOrAbsent,
    Json.objArrOrAbsent,
    h1, h2, h3, h4, h5, h6, h7, h8, h9, h10, h11, h12, h13, h14, h15, h16, h17, h18, h19,
    h20, h21]

/-- A member whose name the model does not read is ignored: setting it, to
any value, changes no verdict. This is §2.5 for a Compatible extension, whose
parameters "can safely [be] ignore[d]", for a reader that is not asked to
support it. A name listed in `critical` is another matter: see
`criticalSupported`. -/
theorem valid05_set_unknown {supported : List String} {v : Json} {k : String} (x : Json)
    (hk : k ∉ knownTop) : valid05 supported (v.set k x) = valid05 supported v :=
  valid05_congr fun n hn => Json.get?_set_ne (k := n) (k' := k) (fun e => hk (e ▸ hn)) v x

/-- Removing a member whose name the model does not read changes no
verdict. -/
theorem valid05_erase_unknown {supported : List String} {v : Json} {k : String}
    (hk : k ∉ knownTop) : valid05 supported (v.erase k) = valid05 supported v :=
  valid05_congr fun n hn => Json.get?_erase_ne (k := n) (k' := k) (fun e => hk (e ▸ hn)) v

/-- Adding an unknown member keeps a valid vCon valid. -/
theorem valid05_add_unknown {supported : List String} {v : Json} {k : String} (x : Json)
    (hk : k ∉ knownTop) (h : valid05 supported v = true) :
    valid05 supported (v.set k x) = true := by
  rw [valid05_set_unknown x hk]; exact h

/-- A reader that supports more extensions accepts every vCon a reader that
supports fewer accepts (§2.5: only `critical` names can cause a refusal). -/
theorem valid05_mono_supported {s t : List String} {v : Json}
    (hst : ∀ n ∈ s, n ∈ t) (h : valid05 s v = true) : valid05 t v = true := by
  have H := (valid05_iff_holds s v).mp h
  apply (valid05_iff_holds t v).mpr
  refine { H with r_2_5_critical_refuse := ?_ }
  have := H.r_2_5_critical_refuse
  simp only [criticalSupported, List.all_eq_true, List.contains_iff_mem] at this ⊢
  exact fun c hc => hst c (this c hc)

/-- With no `critical` member, the supported set does not matter. -/
theorem valid05_no_critical {s t : List String} {v : Json}
    (hc : v.has "critical" = false) : valid05 s v = valid05 t v := by
  have : v.names "critical" = [] := by
    simp only [Json.has, Option.isSome_eq_false_iff, Option.isNone_iff_eq_none] at hc
    simp [Json.names, hc]
  simp [valid05, rules, criticalSupported, this]

end VconCore05
