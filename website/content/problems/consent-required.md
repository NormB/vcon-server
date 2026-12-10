+++
title = "consent-required"
template = "problem.html"
[extra]
status = 403
problem_title = "The vCon has no consent in force: no record, revoked or expired"
+++

## When

The tenant requires consent (its setting `consent_required` is on) and a read of the vCon finds no consent in force: the vCon has no consent record, its record was revoked, or its `expires_at` has come. The uuid is judged by its record alone, so a uuid that holds no vCon answers the same. The MCP tool `vcon_get` also answers this for such a tenant, whatever the record says, because it takes no purpose.

## What to do

Have a key with the `write` scope set the record with `PUT /vcons/{uuid}/consent`, which also clears a revocation, then read again with a `Purpose` header. Or have the tenant administrator turn `consent_required` off.
