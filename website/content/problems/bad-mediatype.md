+++
title = "bad-mediatype"
template = "problem.html"
[extra]
status = 422
problem_title = "A mediatype is not a type and a subtype"
+++

## When

A `mediatype` is not a string of a type, a slash and a subtype, such as `audio/x-wav` or `text/plain; charset=utf-8`.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Write the media type as section 5.1 of RFC 2045 has it.
