+++
title = "missing-chain"
template = "problem.html"
[extra]
status = 422
problem_title = "A signature has no x5c or x5u"
+++

## When

The `header` of a signature of a signed vCon has neither `x5c` nor `x5u`. A chain in the protected header alone does not count: both versions of the vCon draft ask for it in the unprotected header.

## What to do

Put the signer's certificate chain in the signature's `header`, as `x5c`, or an https URL of it, as `x5u`.
