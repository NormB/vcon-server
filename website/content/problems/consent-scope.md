+++
title = "consent-scope"
template = "problem.html"
[extra]
status = 403
problem_title = "The consent record's scope does not allow this view"
+++

## When

The tenant requires consent and the vCon has a consent record in force that lists the purpose, but its `scope` is `summary` and the read asks for more than the masked view: the vCon as stored, or a `reveal` of any part. `summary` allows `view=masked` alone.

## What to do

Ask for `?view=masked`, or have a key with the `write` scope set the record's `scope` to `full`.
