+++
title = "ambiguous-form"
template = "problem.html"
[extra]
status = 422
problem_title = "The body is in more than one vCon form"
+++

## When

The object has the members of more than one form: `payload` with `signatures` (signed), `ciphertext` with `recipients` (encrypted), and any of `parties`, `dialog`, `analysis`, `attachments`, `sessions`, `events` (unsigned). The draft does not say which of them such a body is in, so it is refused.

## What to do

Send the vCon in one form. A signed vCon that is then encrypted is a JWE whose plaintext is the JWS.
