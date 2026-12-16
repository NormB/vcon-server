+++
title = "bad-index"
template = "problem.html"
[extra]
status = 422
problem_title = "An index names no element of its array"
+++

## When

A member that holds an index into `parties`, `dialog`, `sessions`, `attachments` or `analysis` is not a whole number from 0 to 2^53-1 (or an array of them, where the draft allows one), or names an element the array does not have. `7.0` and `"7"` are not indices.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Count from 0, and name only elements the vCon has.
