+++
title = "erasure-unsupported"
template = "problem.html"
[extra]
status = 422
problem_title = "The vCon cannot be rewritten: it is amended or is not one JSON object"
+++

## When

`POST /vcons/{uuid}/erase-party` finds that the current version has an `amended_from` member, which draft-ietf-vcon-vcon-core-05 does not allow together with the `redacted_from` member an erasure adds, or that its body is not one JSON object. A vCon of 0.4.0 is refused for `amended`, which core-04 does not allow together with `redacted`.

## What to do

Erase the vCon whole, with a delete and a purge, or store a version without the `amended_from` member (`amended` in a vCon of 0.4.0) first. A signed or encrypted vCon is refused with [`immutable`](@/problems/immutable.md).
