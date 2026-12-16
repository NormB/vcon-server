+++
title = "bad-member-type"
template = "problem.html"
[extra]
status = 422
problem_title = "A member is not of the type its draft gives it"
+++

## When

A member is not of the JSON type the draft gives it: `parties`, `dialog`, `analysis`, `attachments`, `sessions` or `events` is not an array of objects, or `subject` is not a string.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Write the member as the draft has it. An array that has nothing in it is `[]`, or is left out.
