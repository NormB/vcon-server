+++
title = "purpose-not-allowed"
template = "problem.html"
[extra]
status = 403
problem_title = "The consent record does not list this purpose"
+++

## When

The tenant requires consent and the vCon has a consent record in force, but the `Purpose` header names a purpose its `purposes` do not list.

## What to do

Read the record with `GET /vcons/{uuid}/consent` and send one of its purposes, or have a key with the `write` scope add the purpose to the record.
