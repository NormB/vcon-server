+++
title = "bad-date"
template = "problem.html"
[extra]
status = 422
problem_title = "A date is not an RFC 3339 date and time"
+++

## When

A member that holds a date, such as `created_at`, `updated_at`, the `start` of a session, a dialog or an attachment, or the `time` of an event, is not a string in the form of RFC 3339: a date, `T`, a time and an offset, as in `2026-10-23T12:00:00Z` or `2026-10-23T08:00:00.250-04:00`.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Write the date with its time and its offset from UTC. A date alone, a time with no offset, a space in place of `T` and a number of seconds are not taken.
