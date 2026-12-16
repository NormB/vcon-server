+++
title = "bad-event"
template = "problem.html"
[extra]
status = 422
problem_title = "An event is not well formed"
+++

## When

An Event Object does not have the members its `type` needs, or has one its `type` must not have, by Tables 2 to 4 of draft-ietf-vcon-vcon-core-05. A `join` has `sessions` and `party`; a `keydown` has `button`; a transfer has `transferee` and a single index in `sessions`; a `channel-contributors` has `dialog`, a recording, and `channel`, and has neither `sessions` nor `party`. Every event has `type` and `time`.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Give the event the members of its type and no member of another type.
