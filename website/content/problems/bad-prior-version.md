+++
title = "bad-prior-version"
template = "problem.html"
[extra]
status = 422
problem_title = "The link to the prior vCon is not well formed"
+++

## When

The link to the vCon this one was made from is not well formed: both `redacted_from` and `amended_from` are there, `redacted_from` has no `type`, `amended_from` has neither `uuid` nor `url`, or a link has `url` and no `content_hash`. In a vCon of 0.4.0 the members are `redacted` and `amended`.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Send one link, not both. Give a redaction its `type`, and give a link that has a `url` the `content_hash` of what the URL holds.
