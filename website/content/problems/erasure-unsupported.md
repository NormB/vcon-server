+++
title = "erasure-unsupported"
template = "problem.html"
[extra]
status = 422
problem_title = "The vCon cannot be rewritten: it is amended or is not one JSON object"
+++

## When

`POST /vcons/{uuid}/erase-party` finds that the current version has an `amended` member, which core-04 does not allow together with the `redacted` member an erasure adds, or that its body is not one JSON object. A vCon of 0.5.0 is refused for `amended_from`, which core-05 does not allow together with `redacted_from`.

## What to do

Erase the vCon whole, with a delete and a purge, or store a version without the `amended` or `amended_from` member first. A signed or encrypted vCon is refused with [`immutable`](@/problems/immutable.md).
