+++
title = "missing-session"
template = "problem.html"
[extra]
status = 422
problem_title = "A dialog or an event has no session"
+++

## When

A vCon of 0.5.0 has an object in `dialog` or in `events`, and `sessions` is missing or empty.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Add the Session Object the dialog or the event belongs to. A vCon written for 0.4.0, which has no sessions, says `"vcon": "0.4.0"`.
