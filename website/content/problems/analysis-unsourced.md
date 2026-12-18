+++
title = "analysis-unsourced"
template = "problem.html"
[extra]
status = 422
problem_title = "An analysis entry does not name its dialog and vendor"
+++

## When

The tenant's setting `analysis_sources` is `require`, and the vCon being stored has an entry in `analysis` that:

- is not an object;
- has no `dialog`, or a `dialog` that is not a whole number from 0, or a non-empty array of them, each less than the number of entries in the vCon's `dialog`;
- has no `vendor`, or a `vendor` that is not a non-empty string.

In a vCon of 0.5.0 the entry may name `sessions`, `attachment` or `analysis` in place of `dialog`, or beside it, in the same way against its own array. It is refused when it has none of the four, when one it has names an entry that does not exist, or when it names itself.

A signed vCon is checked on the vCon it signs. An encrypted vCon is checked on the vCon inside when the server's operator gave the tenant a decryption key (`[decryption]`) and `encrypted_vcons` is not `refuse`. Without such a key the server cannot read it: it is refused with [`encrypted-refused`](@/problems/encrypted-refused.md) instead, unless the tenant's `encrypted_vcons` is `accept`. Nothing is stored, and the refusal is recorded in the audit log.

## What to do

Give each insight the `dialog` it was derived from (an index, or an array of indices, into the vCon's `dialog` array) and the `vendor` that made it, and send the vCon again. To store insights without a source, ask the tenant's administrator to set `analysis_sources` to `off`; see [administer a tenant with a key](@/docs/tenant-administration.md).
