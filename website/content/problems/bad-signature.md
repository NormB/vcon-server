+++
title = "bad-signature"
template = "problem.html"
[extra]
status = 422
problem_title = "No signature is by a trusted key"
+++

## When

The server is set with `signatures.require = true`, and none of the signatures of the signed vCon verifies with a key in `signatures.trusted_keys`: the signature is not made by a trusted key, names an algorithm other than `RS256`, `ES256`, `ES384` or `EdDSA`, names a `kid` no trusted key has, or the signed body cannot be read as a JWS. A signature object cannot be read when it has no `header` or no `signature`, when its `protected` member decodes to an empty object, or when a name is in both of its headers.

## What to do

Sign the vCon with a key the operator trusts. Name its algorithm in the protected header, or else in `header`, and its `kid` in either; give each signature a `header` with `x5c` or `x5u`. To see which keys the server trusts, ask its operator; see [signed vCons](@/docs/configuration.md#signed-vcons).
