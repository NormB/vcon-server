+++
title = "repeated-header-parameter"
template = "problem.html"
[extra]
status = 422
problem_title = "A header parameter is in two headers"
+++

## When

- In a signed vCon, a parameter is in both the protected header and the `header` of one signature with two different values.
- In a signed vCon that says `"vcon": "0.5.0"`, a parameter is in both headers of one signature, whatever its values: section 6.2.2 of [draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/) forbids it.
- In an encrypted vCon, a parameter is in more than one of the protected header, `unprotected` and a recipient's `header`, whatever its values: section 6.3 of the same draft forbids it. Two recipients may each name a parameter in their own `header`.

A signed `0.4.0` vCon that repeats a parameter with one value is stored: some writers of that syntax did, and so does the signed example of draft -04. An encrypted vCon does not show the version of the vCon inside it, so it is held to draft -05: the encrypted example of draft -04, which has `enc` in three headers, is refused.

## What to do

Write each header parameter in one header.
