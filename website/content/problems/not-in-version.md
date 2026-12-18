+++
title = "not-in-version"
template = "problem.html"
[extra]
status = 422
problem_title = "A member or a type is not of the vCon's version"
+++

## When

The vCon says it is of one version and has a member or a type that version does not have. A vCon of 0.5.0 has `redacted` or `amended` (now `redacted_from` and `amended_from`), `group`, a dialog of type `transfer` or `recording-set`, or `party_history`, `originator`, `recordings`, `recording_set` or a transfer member in a dialog. A vCon of 0.4.0 has none of `parties`, `dialog`, `analysis` and `attachments`.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Write the vCon as its version has it, or set `vcon` to the version it is written in. In 0.5.0 a transfer and what a party did are Event Objects in `events`, and the originator is a member of the Session Object.
