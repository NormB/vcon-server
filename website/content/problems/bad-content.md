+++
title = "bad-content"
template = "problem.html"
[extra]
status = 422
problem_title = "Inline or external content is not well formed"
+++

## When

The content of a dialog, an attachment or an analysis, or a link to a prior vCon, is not as section 2 of the draft has it: a `body` that is not empty has no `encoding`, a `body` under `base64url` is not base64url without padding, a `url` has no `content_hash`, a `url` is not an `https` URL, a `content_hash` beside a `body` with no `url` is not the hash of that body, or a `content_hash` is not an algorithm in lower case, a hyphen and the digest in base64url, such as `sha512-…`. In a vCon of 0.4.0 an `encoding` is not `base64url`, `json` or `none`.

The answer names the rule that is broken in `rule`, the draft that states it in `draft`, the place in the vCon as a JSON Pointer in `pointer`, and what the rule requires in `detail`. What is checked, by draft, is on [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).

## What to do

Give inline content its `encoding`, and external content an `https` URL and the hash of what the URL holds.
