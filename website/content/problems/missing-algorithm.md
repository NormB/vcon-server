+++
title = "missing-algorithm"
template = "problem.html"
[extra]
status = 422
problem_title = "No header names alg or enc"
+++

## When

- In a signed vCon, a signature has `alg` in neither its protected header nor its `header`.
- In an encrypted vCon, `enc` is in neither the protected header nor `unprotected`; or `alg` is in neither of those nor in the `header` of every recipient.

## What to do

Name the algorithm. For a signature, put `alg` in the protected header, where the signature covers it. For an encrypted vCon, put `enc` in the protected header or in `unprotected`, and `alg` there or in each recipient's `header`.
