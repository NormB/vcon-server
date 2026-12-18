+++
title = "bad-dialog"
template = "problem.html"
[extra]
status = 422
problem_title = "A dialog is not well formed"
+++

## When

A Dialog Object is not as the draft has it: it is not the empty object and has no `type` (in a vCon of 0.4.0, it has no `type`), it is `incomplete` and has no `disposition` or has content, it has a `body` and no `mediatype`, its `duration` is not a number of seconds from 0 up, its `session_id` does not follow its `parties`, a member is not of its type, its `redacted_segments` is not an array of objects each with `start` and `end`, an inline recording of two or more channels has no `parties` entry for each channel, or a placeholder dialog of a consultative call is neither a recording nor an incomplete dialog. In a vCon of 0.4.0 its `type` or `disposition` is not one the draft lists, it has a member Table 1 forbids for its type, or a `party_history` entry is not well formed.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Write the dialog as its draft has it: section 4.5 of draft-ietf-vcon-vcon-core-05, or section 4.3 of draft-ietf-vcon-vcon-core-04.
