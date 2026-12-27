+++
title = "bad-signature"
template = "problem.html"
[extra]
status = 422
problem_title = "No signature is by a trusted key"
+++

## When

The server is set with `signatures.require = true`, and none of the signatures of the signed vCon verifies with a key in `signatures.trusted_keys`: the signature is not made by a trusted key, names an algorithm other than `RS256`, `ES256`, `ES384`, `EdDSA` and, since 0.7.0, `ML-DSA-44`, `ML-DSA-65` or `ML-DSA-87`, names one that `signatures.algorithms` leaves out, names a `kid` no trusted key has, has a `crit` parameter (since 0.7.1), or the signed body cannot be read as a JWS. A signature object cannot be read when it has no `header` or no `signature`, when its `protected` member decodes to an empty object, or when a name is in both of its headers.

A `crit` names extensions that a reader must know ([RFC 7515](https://www.rfc-editor.org/rfc/rfc7515#section-4.1.11)), and the server knows none. The `detail` tells one that names an extension from one that is malformed. One such signature, or one of an unknown algorithm, does not refuse a vCon that a trusted key signed too.

From 0.7.0 the member `detail` says which of these it was. Since 0.7.4 it gives the number and the limit for more than 16 signatures in the outer layer and for a `crit` of more than 16 names.

Since 0.7.4 it is also the answer when the signature names no `kid` and the server would have to try too many trusted keys. For such a signature the server tries the trusted key that its first `x5c` certificate holds, then the others of its algorithm, and at most 64 keys for one vCon beyond the first for each signature.

## What to do

Sign the vCon with a key the operator trusts, without `crit`. Name its algorithm in the protected header, or else in `header`, and its `kid` in either; give each signature a `header` with `x5c` or `x5u`. To see which keys the server trusts, ask its operator; see [signed vCons](@/docs/configuration.md#signed-vcons).
