+++
title = "unsigned"
template = "problem.html"
[extra]
status = 422
problem_title = "The vCon is not signed"
+++

## When

Since 0.7.2. The server is set with `signatures.refuse_unsigned = true`, and the vCon being stored has no signature. The server takes only vCons that a key in `signatures.trusted_keys` signed. A signed vCon that no trusted key signed is refused with [`bad-signature`](@/problems/bad-signature.md) instead, and an encrypted one that the server cannot open with [`encrypted-refused`](@/problems/encrypted-refused.md).

Nothing is stored, and the refusal is recorded in the audit log.

## What to do

Sign the vCon with a key the operator trusts, and send it again. To see which keys the server trusts, ask its operator; see [only signed vCons](@/docs/configuration.md#only-signed-vcons).
