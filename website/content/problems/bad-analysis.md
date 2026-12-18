+++
title = "bad-analysis"
template = "problem.html"
[extra]
status = 422
problem_title = "An analysis is not well formed"
+++

## When

An Analysis Object is not as the draft has it: it has no `type` or no `vendor`, it lists its own index in `analysis` (0.5.0), or `type`, `filename`, `product` or `schema` is not a string.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Name the analysis's `type` and the `vendor` of the software that made it, and list in `analysis` only the other analyses it was made from.
