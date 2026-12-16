/-
SPDX-License-Identifier: MIT OR Apache-2.0
SPDX-FileCopyrightText: The vcon-server contributors
-/
import Lean
import VconCore05.Theorems
import VconCore05.MigrateProof
import VconCore05.More
import VconCore05.Render

/-!
# No `sorry`, no axiom of our own

`#audit_axioms` fails the build when anything in the `VconCore05` namespace
rests on an axiom other than the three of Lean's core that every
classical proof may use. A `sorry` is the axiom `sorryAx`, `native_decide`
is `Lean.ofReduceBool`, and an `axiom` declared here is itself: each is
refused, with the declarations that depend on it. It also fails when a
theorem the documentation names is missing, so that a build that lost the
proofs cannot pass.
-/

open Lean Elab Command

namespace VconCore05.Audit

/-- The axioms of Lean's core a proof here may rest on. -/
def allowed : List Name := [``propext, ``Quot.sound, ``Classical.choice]

/-- The theorems the documentation names. -/
def required : List Name := [
  `VconCore05.classify_one_iff, `VconCore05.classify_unique,
  `VconCore05.classify_one_exclusive, `VconCore05.classify_none_iff,
  `VconCore05.classify_ambiguous_iff, `VconCore05.classify_total,
  `VconCore05.valid05_iff_holds, `VconCore05.valid05_iff_rules,
  `VconCore05.violations_nil_iff, `VconCore05.firstViolation_none_iff,
  `VconCore05.firstViolation_eq_head, `VconCore05.valid05_iff_no_violation,
  `VconCore05.refOk_lt, `VconCore05.valid05_no_dangling,
  `VconCore05.valid05_session_exists, `VconCore05.valid05_attachment_anchored,
  `VconCore05.valid05_no_self_analysis, `VconCore05.valid05_contributors_recording,
  `VconCore05.valid05_congr, `VconCore05.valid05_set_unknown,
  `VconCore05.valid05_erase_unknown, `VconCore05.valid05_add_unknown,
  `VconCore05.valid05_mono_supported, `VconCore05.valid05_no_critical,
  `VconCore05.valid04_iff, `VconCore05.migrate_holds, `VconCore05.migrate_valid,
  `VconCore05.migrate_needs_transfer_start,
  `VconCore05.mem_allRules_of_mem_rules, `VconCore05.mem_allRules_of_extra,
  `VconCore05.validAll_iff, `VconCore05.validAll_valid05,
  `VconCore05.violationsAll_nil_iff, `VconCore05.validAll_iff_no_violation,
  `VconCore05.noDup_spec]

/-- Every axiom reachable from `roots`, walking each constant once. -/
partial def reachableAxioms (env : Environment) (roots : Array Name) : Array Name := Id.run do
  let mut seen : NameSet := {}
  let mut todo := roots
  let mut found : Array Name := #[]
  while h : todo.size > 0 do
    let n := todo[todo.size - 1]
    todo := todo.pop
    if seen.contains n then continue
    seen := seen.insert n
    match env.find? n with
    | none => pure ()
    | some info =>
      if info matches .axiomInfo _ then found := found.push n
      for c in info.getUsedConstantsAsSet do
        if !seen.contains c then todo := todo.push c
  return found

elab "#audit_axioms" : command => do
  let env ← getEnv
  let ours := env.constants.fold (init := #[]) fun acc n _ =>
    if (`VconCore05).isPrefixOf n then acc.push n else acc
  let theorems := ours.filter fun n => env.find? n matches some (.thmInfo _)
  for n in required do
    unless theorems.contains n do
      throwError "the theorem {n} is missing"
  let bad := (reachableAxioms env ours).filter fun a => !allowed.contains a
  unless bad.isEmpty do
    let mut lines : Array MessageData := #[]
    for n in theorems do
      let axs ← liftCoreM (collectAxioms n)
      let used := axs.filter fun a => !allowed.contains a
      unless used.isEmpty do
        lines := lines.push m!"{n} rests on {used.toList}"
    throwError "axioms outside Lean's core: {bad.toList}\n{MessageData.joinSep lines.toList "\n"}"
  logInfo m!"{theorems.size} theorems, {ours.size} declarations: no sorry, \
    no axiom beyond {allowed}"

end VconCore05.Audit

#audit_axioms
