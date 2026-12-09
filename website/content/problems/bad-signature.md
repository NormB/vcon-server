+++
title = "bad-signature"
template = "problem.html"
[extra]
status = 422
problem_title = "No signature is by a trusted key"
+++

## When

The server is set with `signatures.require = true`, and none of the signatures of the signed vCon verifies with a key in `signatures.trusted_keys`: the signature is not made by a trusted key, names an algorithm other than `ES256`, `ES384` or `EdDSA`, names a `kid` no trusted key has, or the signed body cannot be read as a JWS.

## What to do

Sign the vCon with a key the operator trusts, naming its `kid` and algorithm in the protected header. To see which keys the server trusts, ask its operator; see [signed vCons](@/docs/configuration.md#signed-vcons).
