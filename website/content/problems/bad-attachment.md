+++
title = "bad-attachment"
template = "problem.html"
[extra]
status = 422
problem_title = "An attachment is not well formed"
+++

## When

An Attachment Object is not as the draft has it: it has no `start`, it has no `party`, it has neither `dialog` nor `session` (in a vCon of 0.4.0, no `dialog`), it has a `body` and no `mediatype`, or `purpose` or `filename` is not a string.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Give the attachment its `start`, name the party it came from and the dialog or the session it belongs to, and give inline content its `mediatype`.
