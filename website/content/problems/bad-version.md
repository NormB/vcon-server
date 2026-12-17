+++
title = "bad-version"
template = "problem.html"
[extra]
status = 422
problem_title = "The vcon member is missing, or is neither 0.4.0 nor 0.5.0"
+++

## When

The `vcon` member of the vCon, or of the vCon inside a signed one, is missing (rule `4.1.1-present`), or is not the string `"0.4.0"` or `"0.5.0"` (rule `4.1.1-value`).

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Write the vCon in syntax version 0.5.0 (draft-ietf-vcon-vcon-core-05) and set `vcon` to `"0.5.0"`. A vCon that says `"0.4.0"` is held to draft-ietf-vcon-vcon-core-04. A vCon with no `vcon` member is refused unless the tenant's setting `unversioned_vcons` is `accept`; then it is taken, with a warning, when it keeps the rules of either version.
