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

An `enc` in a recipient's `header` does not count. Section 6.3 of [draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/) lists `enc` in the protected header and in the unprotected object, and it is one content encryption for every recipient (RFC 7516, section 7.2.1), so an encrypted vCon that names it for one recipient alone is refused with this problem.

## What to do

Name the algorithm. For a signature, put `alg` in the protected header, where the signature covers it. For an encrypted vCon, put `enc` in the protected header or in `unprotected`, never in a recipient's `header`, and `alg` there or in each recipient's `header`.
