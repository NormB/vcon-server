+++
title = "bad-redacted-string"
template = "problem.html"
[extra]
status = 422
problem_title = "A redacted string is not well formed"
+++

## When

A vCon that says `"vcon": "0.5.0"` has a `redacted_strings` that is not as sections 4.1.16 and 4.8 of the draft have it: it is not an array of objects, an entry has no `ref` or one that is not a whole number from 1 to 99999, two entries have the same `ref`, or a `type` or an `orig` is not a string.

A reference in the vCon's text, `__REDACTED_REF_` and digits, is never refused. One with no entry is text of the conversation, as the draft says.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Give each redacted substring one entry, with a `ref` of its own from 1 to 99999.
