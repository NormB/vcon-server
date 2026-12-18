+++
title = "bad-session"
template = "problem.html"
[extra]
status = 422
problem_title = "A session is not well formed"
+++

## When

A Session Object, or a Session_Reference Object in its `sessions`, is not well formed: a reference has no `session` or no `type`, or has a `description` that is not a string; a `duration` is not a number of seconds from 0 up; or a `session_id` is not an object whose `local` and `remote` are strings.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Write the session as section 4.2 of draft-ietf-vcon-vcon-core-05 has it.
