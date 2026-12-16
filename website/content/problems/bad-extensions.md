+++
title = "bad-extensions"
template = "problem.html"
[extra]
status = 422
problem_title = "extensions does not list what the vCon uses"
+++

## When

`extensions` is not an array of strings, a name in `critical` is not also in `extensions`, or the vCon uses a value that only an extension can define, such as a dialog `type` or an `encoding` the draft does not have, and `extensions` names no extension.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

List in `extensions` the name of every extension the vCon uses, and in `critical` only names that `extensions` has.
