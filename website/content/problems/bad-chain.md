+++
title = "bad-chain"
template = "problem.html"
[extra]
status = 422
problem_title = "An x5c or x5u is malformed"
+++

## When

In a header of a signature of a signed vCon:

- `x5c` is not an array of one string or more, each one base64 with its padding (not base64url) and not empty; or
- `x5u` is not an https URL with a host.

The certificates themselves are not read.

## What to do

Write `x5c` as RFC 7515 section 4.1.6 says, each certificate as base64 of its DER form, and `x5u` as an https URL.
