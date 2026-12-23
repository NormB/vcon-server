+++
title = "quota-exceeded"
template = "problem.html"
[extra]
status = 507
problem_title = "The write would pass the tenant's storage quota"
+++

## When

A store (`POST /vcons`) or a replace (`PUT /vcons/{uuid}`) would take the tenant past its storage quota, and nothing was kept. The quota is the tenant's own, where an operator set one, or else `limits.quota.bytes` or `limits.quota.vcons` in the [configuration](@/docs/configuration.md) (see [tenant limits](@/docs/tenant-limits.md)). The problem's members say which quota and how far:

- `limit`: `"bytes"` or `"vcons"`.
- `used`: the tenant's usage of that quota before the write.
- `quota`: the quota.

A tenant's bytes are the bodies of every version it keeps, as they were sent: a replace adds its whole body, since the version it replaces is kept, and a deleted vCon counts until it is purged. Reads, lists, deletes, restores, legal holds and, since 0.6.5, the [erasure of a party](@/docs/erase-party.md) still work at the quota. A store of the bytes a vCon already holds answers 200, as it always does, since it writes nothing.

## What to do

Free room or ask for more. Versions are freed when they are purged, under the tenant's retention period, unless a legal hold keeps them. The operator can read each tenant's usage with `vcon-server check`, raise the tenant's own quota with `PUT /admin/tenants/{id}/limits` or `vcon-server tenant limits`, raise `[limits.quota]` and restart the server, or shorten the tenant's retention.
