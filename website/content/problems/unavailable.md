+++
title = "unavailable"
template = "problem.html"
[extra]
status = 503
problem_title = "The service cannot answer now"
+++

## When

The server cannot read what the request needs right now, such as the key table; or the key's tenant is being removed. Since 0.6.3 it is also the answer when other work held the tenant's catalog for the 30 seconds a request waits for it. Nothing was stored or changed then.

Since 0.7.4 it is also the answer when the server, or this tenant on it, holds as many bytes of bodies as [`limits.body_memory`](@/docs/configuration.md#the-bodies-held-at-once) allows. The answer has a `detail` that says so. A write was not done. A read was not done either, and is in the audit log with the status 503.

Since 0.8.0 it is also the answer to an erasure of a party when the key's tenant has as many of them running as [it may](@/docs/configuration.md#fixed-limits). Nothing was erased, and the refusal is in the audit log with the status 503.

## What to do

If the answer has a `Retry-After` header, send the request again after that many seconds. Otherwise retry with backoff. If its tenant was being removed, the key will soon answer `unauthorized`.
